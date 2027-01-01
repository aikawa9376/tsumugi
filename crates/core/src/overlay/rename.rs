//! A name being edited where it is shown.

use tsumugi_model::{EnvironmentId, Session};
use tsumugi_protocol::Request;

use crate::chrome::status_line;
use crate::content::Tab;
use crate::effect::Effect;
use crate::state::ViewState;
use crate::tree::nav::Item;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Sidebar,
    Tab,
    Pane,
    Floating,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Session(String),
    Terminal(u128),
    Tab(u64),
}

impl Target {
    pub fn strip(tab: &crate::content::ContentTab<Tab>) -> Option<Self> {
        if tab.windows().len() > 1 {
            Some(Self::Tab(tab.key()))
        } else {
            Self::pane(&tab.focused().shows)
        }
    }

    pub fn pane(tab: &Tab) -> Option<Self> {
        match tab {
            Tab::Session(_, id) => Some(Self::Session(id.clone())),
            Tab::Terminal(_, id) => Some(Self::Terminal(*id)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The environment the session runs in.
    pub environment: EnvironmentId,
    pub id: Target,
    /// What it is called now.
    pub was: String,
    pub text: String,
    pub place: Place,
}

impl Rename {
    /// Start renaming `session` of `environment`, with its name to change.
    pub fn of(environment: &EnvironmentId, session: &Session, place: Place) -> Self {
        Self {
            environment: environment.clone(),
            id: Target::Session(session.id.clone()),
            was: session.name.clone(),
            text: session.name.clone(),
            place,
        }
    }

    pub fn is_for(&self, environment: &EnvironmentId, id: &Target, place: Place) -> bool {
        self.environment == *environment && self.id == *id && self.place == place
    }

    pub fn take(
        editing: &mut Option<Self>,
        environment: &EnvironmentId,
        id: &Target,
        place: Place,
    ) -> Option<Self> {
        if editing
            .as_ref()
            .is_some_and(|r| r.is_for(environment, id, place))
        {
            editing.take()
        } else {
            None
        }
    }

    /// The new name typed. `None` when there is none.
    pub fn name(&self) -> Option<String> {
        let name = self.text.trim();
        (!name.is_empty() && name != self.was).then(|| name.to_string())
    }

    /// Whether the name was emptied, which hands naming back to its agent.
    pub fn emptied(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// Start typing a new name for the session `id` of `environment` where
/// `place` shows it; a session waiting on an answer is answered first.
pub(crate) fn start_rename(
    state: &mut ViewState,
    environment: &EnvironmentId,
    id: &Target,
    place: Place,
) -> Vec<Effect> {
    let id = match id {
        Target::Tab(key) => {
            if let Some(tab) = state
                .content
                .windows
                .tabs()
                .iter()
                .find(|t| t.key() == *key && t.windows().len() > 1)
            {
                let was = tab.title.clone().unwrap_or_default();
                state.overlays.rename = Some(Rename {
                    environment: environment.clone(),
                    id: id.clone(),
                    text: was.clone(),
                    was,
                    place,
                });
            }
            return Vec::new();
        }
        Target::Session(id) => id,
        Target::Terminal(number) => {
            if let Some(t) = crate::tree::terminals(state.hosts.work(environment))
                .iter()
                .find(|t| t.id == *number)
            {
                let was = state.content.terminal_signals.name(environment, t);
                state.overlays.rename = Some(Rename {
                    environment: environment.clone(),
                    id: id.clone(),
                    text: was.clone(),
                    was,
                    place,
                });
            }
            return Vec::new();
        }
    };
    match state.hosts.session(environment, id).map(|(_, s)| s) {
        Some(s) if s.state.takes_every_key() => {
            let text = format!("Answer {} first, then rename it", s.name);
            status_line::notice(&mut state.chrome.status, text)
        }
        Some(s) => {
            state.overlays.rename = Some(Rename::of(environment, s, place));
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// The name typed so far in the field for `id` of `environment` where
/// `place` shows it.
pub(crate) fn type_name(
    state: &mut ViewState,
    environment: &EnvironmentId,
    id: &Target,
    place: Place,
    text: String,
) -> Vec<Effect> {
    if let Some(r) = state
        .overlays
        .rename
        .as_mut()
        .filter(|r| r.is_for(environment, id, place))
    {
        r.text = text;
    }
    Vec::new()
}

/// The field for `id` of `environment` where `place` shows it left, the
/// name typed kept or given up; an older field leaving takes nothing from a
/// newer one.
pub(crate) fn end_rename(
    state: &mut ViewState,
    environment: &EnvironmentId,
    id: &Target,
    place: Place,
    commit: bool,
) -> Vec<Effect> {
    let Some(r) =
        Rename::take(&mut state.overlays.rename, environment, id, place).filter(|_| commit)
    else {
        return Vec::new();
    };
    let name = r.name();
    let empty = r.emptied();
    let request = match r.id {
        Target::Tab(key) => {
            state
                .content
                .windows
                .rename_tab(key, (!empty).then(|| r.text.trim().to_owned()));
            return Vec::new();
        }
        // Left as it was shown, it goes on following the shell.
        Target::Terminal(_) if name.is_none() && !empty => return Vec::new(),
        Target::Terminal(id) => Request::RenameTerminal { id, name },
        Target::Session(id) => match name {
            Some(name) => {
                let tab = Tab::Session(r.environment.clone(), id.clone());
                let agent = crate::content::agent_of(state, Some(&tab));
                Request::Rename {
                    id,
                    name,
                    was: r.was,
                    agent,
                }
            }
            None if empty => Request::HandBackName { id },
            None => return Vec::new(),
        },
    };
    vec![Effect::Host {
        environment: r.environment,
        request,
    }]
}

/// A name being typed goes when its row or its tab is no longer shown.
pub(crate) fn keep_rename(state: &mut ViewState) {
    let Some(r) = &state.overlays.rename else {
        return;
    };
    let matches = |tab: &Tab| {
        tab.environment() == &r.environment && Target::pane(tab).as_ref() == Some(&r.id)
    };
    let windows = &state.content.windows;
    let shown = match r.place {
        Place::Sidebar if state.sidebar.panel == crate::sidebar::Panel::Agents => {
            state.chrome.panels.layout.show_sidebar
                && matches!(&r.id, Target::Session(id) if state.sidebar.rows().iter().any(|row| row.key == crate::sidebar::NodeKey::session(r.environment.clone(), id.clone())))
        }
        Place::Sidebar => {
            state.chrome.panels.layout.show_sidebar
                && state
                    .tree
                    .rows()
                    .iter()
                    .any(|item| match (item.own(), &r.id) {
                        (Item::Session(e, id) | Item::Waiting(e, id), Target::Session(target)) => {
                            *e == r.environment && id == target
                        }
                        (Item::Terminal(e, id), Target::Terminal(target)) => {
                            *e == r.environment && id == target
                        }
                        _ => false,
                    })
        }
        Place::Tab => windows.tabs().iter().any(|t| {
            t.focused().shows.environment() == &r.environment
                && Target::strip(t).as_ref() == Some(&r.id)
        }),
        Place::Pane => windows.current().is_some_and(|t| {
            t.windows().len() > 1 && t.visible_windows().iter().any(|w| matches(&w.shows))
        }),
        Place::Floating => {
            state.floating.open && crate::floating::shown(state).as_ref().is_some_and(matches)
        }
    };
    if !shown {
        state.overlays.rename = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing;

    fn session(name: &str) -> Session {
        testing::session("a").name(name).build()
    }

    fn here() -> EnvironmentId {
        EnvironmentId::new("here")
    }

    #[test]
    fn only_the_name_and_surface_that_started_editing_hold_the_input() {
        let rename = Rename::of(&here(), &session("api"), Place::Tab);
        assert!(rename.is_for(&here(), &Target::Session("a".into()), Place::Tab));
        assert!(!rename.is_for(
            &EnvironmentId::new("there"),
            &Target::Session("a".into()),
            Place::Tab
        ));
        assert!(!rename.is_for(&here(), &Target::Session("a".into()), Place::Sidebar));
        assert!(!rename.is_for(&here(), &Target::Session("other".into()), Place::Tab));
    }

    #[test]
    fn finishing_an_old_field_cannot_submit_or_cancel_a_new_one() {
        let mut editing = Some(Rename::of(&here(), &session("api"), Place::Tab));
        assert!(
            Rename::take(
                &mut editing,
                &here(),
                &Target::Session("a".into()),
                Place::Sidebar
            )
            .is_none()
        );
        assert!(editing.is_some());
        assert!(
            Rename::take(
                &mut editing,
                &here(),
                &Target::Session("other".into()),
                Place::Tab
            )
            .is_none()
        );
        assert!(
            Rename::take(
                &mut editing,
                &here(),
                &Target::Session("a".into()),
                Place::Tab
            )
            .is_some()
        );
        assert!(
            Rename::take(
                &mut editing,
                &here(),
                &Target::Session("a".into()),
                Place::Tab
            )
            .is_none()
        );
    }

    #[test]
    fn it_starts_from_the_name_shown_and_takes_the_one_typed() {
        let mut r = Rename::of(&here(), &session("api-fix"), Place::Sidebar);
        assert_eq!(r.text, "api-fix");
        r.text = " ログイン修正 ".into();
        assert_eq!(r.name().as_deref(), Some("ログイン修正"));
    }

    #[test]
    fn an_empty_or_unchanged_name_is_no_new_name() {
        let mut r = Rename::of(&here(), &session("api"), Place::Sidebar);
        assert_eq!(r.name(), None);
        r.text = " api ".into();
        assert_eq!(r.name(), None);
        r.text = "  ".into();
        assert_eq!(r.name(), None);
    }
}
