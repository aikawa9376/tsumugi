//! What a listing of the sessions means for what the window shows: looked at
//! each time a host lists them anew, and whenever which sessions are live
//! here changes, as a session ending changes what it means.

use std::collections::BTreeSet;

use tsumugi_model::{EnvironmentId, State, Tree};
use tsumugi_protocol::Listed;

use super::{Content, ContentView, Kept, Tab, close_showing, from_kept};
use crate::chrome::status_line;
use crate::effect::Effect;
use crate::host::Hosts;
use crate::state::ViewState;
use crate::tree::Place;
use crate::tree::nav::{self, Item};

/// The sessions waiting in `next` that were not waiting in `prev`, each as
/// its name and what it waits for, but for those `silenced` names by id.
pub fn newly_waiting(
    prev: &Tree,
    next: &Tree,
    silenced: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let waited = |id: &str| {
        prev.sessions()
            .any(|(_, s)| s.id == id && matches!(s.state, State::Waiting(_)))
    };
    next.sessions()
        .filter_map(|(_, s)| match &s.state {
            State::Waiting(why) if !waited(&s.id) && !silenced(&s.id) => {
                Some((s.name.clone(), why.to_string()))
            }
            _ => None,
        })
        .collect()
}

/// What an environment's listing was looked at with: once any of it changes,
/// it is looked at again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Looked {
    work: crate::host::Revision,
    listing: u64,
    live: BTreeSet<String>,
    fresh: BTreeSet<u128>,
}

/// The content as the window last closed, coming back environment by
/// environment as each one's host first lists its sessions.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Restore {
    kept: Kept<String>,
    /// The environments whose listing the content came back with.
    listed: BTreeSet<EnvironmentId>,
    /// The windows as they last came back, so a change made since tells
    /// that the content is no longer the one kept.
    made: Option<Content<Tab>>,
}

impl Restore {
    pub(crate) fn new(kept: Kept<String>) -> Self {
        Self {
            kept,
            listed: BTreeSet::new(),
            made: None,
        }
    }

    /// What to keep for the next run while the windows are as they came
    /// back: the content kept, tabs of environments not listed yet with it.
    pub(crate) fn kept_while_unchanged(&self, windows: &Content<Tab>) -> Option<&Kept<String>> {
        (self.made.as_ref() == Some(windows)).then_some(&self.kept)
    }

    /// The environments the kept content has a tab of, `window`'s for a tab
    /// kept without one.
    fn environments(&self, window: &EnvironmentId) -> BTreeSet<EnvironmentId> {
        std::iter::once(&self.kept)
            .chain(&self.kept.away)
            .flat_map(|k| {
                Content::from_kept(k.clone(), |name| from_kept(&name, window))
                    .shown()
                    .into_iter()
                    .map(|tab| tab.environment().clone())
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

/// The sessions shown live here, or being attached to, are now `live`.
pub(crate) fn tell_live(
    view: &mut ContentView,
    live: BTreeSet<(EnvironmentId, String)>,
) -> Vec<Effect> {
    view.live = live;
    Vec::new()
}

/// Every environment's listing looked at anew, when it or the sessions live
/// here changed since it last was.
pub(crate) fn listed(state: &mut ViewState) -> Vec<Effect> {
    let environments: Vec<EnvironmentId> = state.hosts.each().map(|(e, _)| e.clone()).collect();
    let mut effects = Vec::new();
    for environment in environments {
        effects.extend(listed_in(state, &environment));
    }
    effects
}

/// The tab that stands for `tab` now, in what `listed` lists: the session
/// or terminal brought back for the one the terminal host took with it.
fn successor(listed: &Listed, tab: &Tab) -> Option<Tab> {
    match tab {
        Tab::Session(environment, id) => listed
            .sessions
            .iter()
            .find(|s| s.restored_from.as_deref() == Some(id.as_str()))
            .map(|s| Tab::Session(environment.clone(), s.id.clone())),
        Tab::Terminal(environment, id) => {
            let old = tsumugi_model::daemon::hex(*id);
            listed
                .terminals
                .iter()
                .find(|t| t.restored_from.as_deref() == Some(old.as_str()))
                .map(|t| Tab::Terminal(environment.clone(), t.id))
        }
        Tab::Browser { .. }
        | Tab::Draft { .. }
        | Tab::Viewer(_, _)
        | Tab::Drawn { .. }
        | Tab::GitHub { .. }
        | Tab::CheckLog { .. }
        | Tab::Board(_)
        | Tab::BotHome { .. }
        | Tab::Diff { .. } => None,
    }
}

/// Whether nothing runs for `tab`, which waits to come back or shows a session
/// whose program exited, so no screen is to be had for it.
pub fn runs_nothing(hosts: &Hosts, tab: &Tab) -> bool {
    waits_to_come_back(hosts, tab) || rest_of(hosts, tab).is_some()
}

/// Whether `tab` shows what the terminal host took with it, waiting in its
/// environment's listing to be brought back.
pub fn waits_to_come_back(hosts: &Hosts, tab: &Tab) -> bool {
    hosts
        .work(tab.environment())
        .and_then(|w| w.tree.listed.as_deref())
        .is_some_and(|listed| waits(listed, tab))
}

/// Why the session `tab` shows runs no program though it is listed; none for
/// a tab of anything else and for a session that runs.
pub fn rest_of(hosts: &Hosts, tab: &Tab) -> Option<tsumugi_model::Rest> {
    let Tab::Session(environment, id) = tab else {
        return None;
    };
    let listed = hosts.work(environment)?.tree.listed.as_deref()?;
    listed.tree.find(id)?.2.rest
}

/// How the program of the session `tab` shows left, once its exit was seen:
/// when it left after it started, and the last lines it wrote.
pub fn exit_of(hosts: &Hosts, tab: &Tab) -> Option<(String, String)> {
    let Tab::Session(environment, id) = tab else {
        return None;
    };
    let listed = hosts.work(environment)?.tree.listed.as_deref()?;
    let session = listed.tree.find(id)?.2;
    let exit = session.exit.as_ref()?;
    Some((exit.said(session.started_ms), exit.tail.clone()))
}

/// Whether `tab` shows what the terminal host took with it, waiting in
/// `listed` to be brought back.
fn waits(listed: &Listed, tab: &Tab) -> bool {
    let id = match tab {
        Tab::Session(_, id) => id.clone(),
        Tab::Terminal(_, id) => tsumugi_model::daemon::hex(*id),
        Tab::Browser { .. }
        | Tab::Draft { .. }
        | Tab::Viewer(_, _)
        | Tab::Drawn { .. }
        | Tab::GitHub { .. }
        | Tab::CheckLog { .. }
        | Tab::Board(_)
        | Tab::BotHome { .. }
        | Tab::Diff { .. } => {
            return false;
        }
    };
    listed.interrupted.iter().any(|i| i.id == id)
}

/// Where `tab` is in what `hosts` list, none for a tab nothing listed
/// shows.
fn listed_at(hosts: &Hosts, tab: &Tab) -> Option<Place> {
    let listed = hosts
        .work(tab.environment())
        .and_then(|w| w.tree.listed.as_deref())?;
    match tab {
        Tab::Session(environment, id) => {
            nav::find(&listed.tree, id).map(|(p, _)| Place::at(environment, p))
        }
        Tab::Terminal(environment, id) => listed
            .terminals
            .iter()
            .find(|s| s.id == *id)
            .map(|s| Place::at(environment, s.cwd.clone())),
        Tab::Browser { .. }
        | Tab::Draft { .. }
        | Tab::Viewer(_, _)
        | Tab::Drawn { .. }
        | Tab::GitHub { .. }
        | Tab::CheckLog { .. }
        | Tab::Board(_)
        | Tab::BotHome { .. }
        | Tab::Diff { .. } => None,
    }
}

/// `environment`'s listing looked at anew, when it or the sessions live
/// here changed since it last was.
fn listed_in(state: &mut ViewState, environment: &EnvironmentId) -> Vec<Effect> {
    let Some(host) = state.hosts.get(environment) else {
        return Vec::new();
    };
    let listing = host.listing_revision();
    let Some((revision, work)) = host.versioned_work() else {
        return Vec::new();
    };
    let Some(now) = work.tree.listed.as_deref() else {
        return Vec::new();
    };
    let view = &mut state.content;
    // A bot's start screen gives way, in place, to the Home Chat once it runs.
    for tab in view
        .shown_in_layouts()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>()
    {
        if let Tab::BotHome {
            environment: at,
            project,
            bot,
        } = &tab
            && at == environment
            && let Some(chat) = crate::tree::listed_bot(Some(work), project, bot)
                .and_then(|bot| nav::home_chats(&now.tree, bot).into_iter().next())
        {
            super::replace(view, &tab, Tab::Session(environment.clone(), chat));
        }
    }
    // What was brought back takes the tabs of what it stands for, in place.
    for tab in view
        .shown_in_layouts()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>()
    {
        if tab.environment() == environment
            && let Some(next) = successor(now, &tab)
        {
            if let (Tab::Session(..), Some(selected)) = (&tab, state.tree.selected.clone())
                && let Item::Session(e, id) = selected.own()
                && Tab::Session(e.clone(), id.clone()) == tab
                && let Tab::Session(e, id) = &next
            {
                let row = Item::Session(e.clone(), id.clone());
                state.tree.selected = Some(match selected {
                    Item::Gathered(_) => Item::Gathered(Box::new(row)),
                    _ => row,
                });
            }
            super::replace(view, &tab, next);
        }
    }
    let live: BTreeSet<String> = view
        .live
        .iter()
        .filter(|(e, _)| e == environment)
        .map(|(_, id)| id.clone())
        .collect();
    // Once listed, a terminal left out of a later listing has ended.
    view.fresh
        .retain(|(e, id)| e != environment || !now.terminals.iter().any(|t| t.id == *id));
    let fresh: BTreeSet<u128> = view
        .fresh
        .iter()
        .filter(|(e, _)| e == environment)
        .map(|(_, id)| *id)
        .collect();
    let key = Looked {
        work: revision,
        listing,
        live: live.clone(),
        fresh: fresh.clone(),
    };
    let looked = view.looked.get(environment);
    let seen = looked.is_some();
    let anew = looked.is_none_or(|was| was.work != revision);
    let relisted = looked.is_none_or(|was| was.listing != listing);
    if looked == Some(&key) {
        return Vec::new();
    }
    if anew {
        let keeper = &state.hosts.environment;
        let own = state.hosts.work(keeper);
        for (env, _) in state
            .hosts
            .each()
            .filter(|(env, _)| environment == keeper || *env == environment)
        {
            view.layouts.index(
                env,
                keeper,
                crate::tree::listed(state.hosts.work(env)),
                crate::tree::listed_projects(own),
                crate::tree::listed_issues(own),
            );
        }
    }
    view.looked.insert(environment.clone(), key);
    if anew {
        state.floating.listed(environment, &now.terminals);
        let floated: BTreeSet<_> = now
            .terminals
            .iter()
            .filter(|t| state.floating.is_floating(environment, t))
            .map(|t| t.id)
            .collect();
        if !floated.is_empty() {
            close_showing(
                view,
                |tab| matches!(tab, Tab::Terminal(e, id) if e == environment && floated.contains(id)),
                None,
            );
        }
    }
    let (sessions, kept_shells, next) = (&now.sessions, &now.terminals, &now.tree);
    let was = view
        .looked_at
        .insert(environment.clone(), next.clone())
        .unwrap_or_default();
    let mut effects = Vec::new();
    // A session started a moment ago, and shown, is placed among its
    // worktree's tabs once listed: below the worktree's top, it is shown
    // there.
    if let Some(Tab::Session(shown_in, id)) = view.active()
        && shown_in == environment
        && view.place.is_some()
        && let Some(p) = nav::find(next, id).map(|(p, _)| Place::at(environment, p))
        && view.place.as_ref() != Some(&p)
        && nav::find(&was, id).is_none()
    {
        view.place = Some(p);
    }
    let of_here =
        |tab: &Tab, id: &str| matches!(tab, Tab::Session(e, s) if e == environment && s == id);
    // A session shown and no longer listed is not in the tree looked at
    // next, though it may stay live here a while yet.
    let shown: Vec<Tab> = view.shown_in_layouts().into_iter().cloned().collect();
    for t in &shown {
        if let Tab::Session(e, id) = t
            && e == environment
            && nav::is_gone(sessions, id)
            && let Some((_, s)) = nav::find(&was, id)
        {
            view.unlisted
                .insert((environment.clone(), id.clone()), s.name.clone());
        }
    }
    view.unlisted.retain(|(e, id), _| {
        e != environment || (nav::is_gone(sessions, id) && shown.iter().any(|t| of_here(t, id)))
    });
    // A session gone from the list gives its windows up as a closed shell
    // does.
    let ended: Vec<String> = view
        .shown_in_layouts()
        .into_iter()
        .filter_map(|t| match t {
            Tab::Session(e, id)
                if e == environment
                    && nav::is_gone(sessions, id)
                    && !live.contains(id)
                    && !waits(now, t) =>
            {
                Some(id.clone())
            }
            _ => None,
        })
        .collect();
    for id in &ended {
        let after = view
            .place
            .as_ref()
            .filter(|p| p.environment == *environment)
            .and_then(|p| {
                let left: Vec<u128> = kept_shells
                    .iter()
                    .filter(|s| s.cwd == p.worktree)
                    .map(|s| s.id)
                    .collect();
                nav::tab_after_closing(environment, next, p, &left)
            });
        // Said, or the window would vanish unexplained.
        if let Some(name) = view.unlisted.remove(&(environment.clone(), id.clone())) {
            effects.extend(status_line::notice(
                &mut state.chrome.status,
                format!("{name} ended"),
            ));
        }
        let gone = Tab::Session(environment.clone(), id.clone());
        close_showing(view, |t| *t == gone, after);
    }
    // A stopped terminal may have no attached pane to report its exit. A
    // command's kept program never exits, so auto-close uses its recorded
    // status once; opening its output again leaves it open.
    let close_successful_commands = state
        .hosts
        .settings(environment, &state.config.settings)
        .close_successful_commands;
    let succeeded: Vec<u128> = kept_shells
        .iter()
        .filter(|t| {
            close_successful_commands
                && t.program == tsumugi_model::TerminalProgram::Command
                && t.exit == Some(0)
                && was
                    .terminal(t.id)
                    .is_none_or(|(_, _, old)| old.exit != Some(0))
        })
        .map(|t| t.id)
        .collect();
    let mut ended_shells: Vec<u128> = view
        .shown_in_layouts()
        .into_iter()
        .filter_map(|tab| match tab {
            Tab::Terminal(e, id)
                if e == environment
                    && !kept_shells.iter().any(|t| t.id == *id)
                    && !fresh.contains(id)
                    && !waits(now, tab) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    ended_shells.extend(succeeded);
    effects.extend(super::terminals_closed(
        view,
        environment,
        Some(work),
        &ended_shells,
    ));
    // A session no longer listed has nothing to show; its pane is closed,
    // and the images its console drew are not kept. Looked at only when the
    // host lists anew, so a pane started since the listing stays.
    if relisted {
        let sessions: BTreeSet<_> = sessions.iter().map(|s| s.id.clone()).collect();
        let terminals: BTreeSet<_> = kept_shells.iter().map(|s| s.id).chain(fresh).collect();
        view.terminal_signals.retain(|tab| match tab {
            Tab::Session(env, id) if env == environment => sessions.contains(id),
            Tab::Terminal(env, id) if env == environment => terminals.contains(id),
            _ => true,
        });
        effects.push(Effect::KeepPanes {
            environment: environment.clone(),
            sessions,
            terminals,
        });
    }
    // Told only of what changed since the window first read the sessions,
    // and only when the settings ask for it.
    if seen && state.config.settings.notify_waiting {
        let mutes = &state.notices.mutes;
        let projects = crate::tree::listed_projects(state.hosts.work(environment));
        let waiting = newly_waiting(&was, next, &|id| {
            mutes.silences(environment, next, projects, id)
        });
        if !waiting.is_empty() {
            effects.push(Effect::NotifyWaiting(waiting));
        }
    }
    restore_listed(state, environment);
    state.content.restored = true;
    effects
}

/// The content as the window last closed comes back with what it shows that
/// is listed, now with `environment`'s tabs too, unless it was changed since
/// it came back or something was opened before it could.
fn restore_listed(state: &mut ViewState, environment: &EnvironmentId) {
    let view = &mut state.content;
    let Some(mut restore) = view.restore.take() else {
        return;
    };
    if !restore.listed.insert(environment.clone()) {
        view.restore = Some(restore);
        return;
    }
    let unchanged = restore
        .made
        .as_ref()
        .map_or(view.windows.is_empty(), |made| *made == view.windows);
    if !unchanged {
        return;
    }
    let own = &state.hosts.environment;
    let hosts = &state.hosts;
    let listed = &restore.listed;
    let was = view.active().cloned();
    view.restore_groups(restore.kept.clone(), |name| {
        let tab = from_kept(&name, own).filter(|tab| listed.contains(tab.environment()))?;
        let listing = hosts
            .work(tab.environment())
            .and_then(|w| w.tree.listed.as_deref());
        let tab = match listing.and_then(|l| successor(l, &tab)) {
            Some(next) => Some(next),
            None => (listed_at(hosts, &tab).is_some() || listing.is_some_and(|l| waits(l, &tab)))
                .then_some(tab),
        }?;
        if let Tab::Terminal(_, id) = &tab
            && listing.is_some_and(|l| l.terminals.iter().any(|t| t.id == *id && t.floating))
        {
            return None;
        }
        Some(tab)
    });
    view.regroup(|tab| listed_at(hosts, tab));
    restore.made = Some(view.windows.clone());
    let done = restore.environments(own).is_subset(&restore.listed);
    let now = view.active().cloned();
    if now != was
        && let Some(tab) = now
    {
        if let Tab::Session(environment, id) = &tab {
            state.tree.selected = Some(Item::Session(environment.clone(), id.clone()));
        }
        view.place = listed_at(hosts, &tab);
    }
    if !done {
        view.restore = Some(restore);
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::{State, Tree, Wait};

    use super::*;
    use crate::testing::session;

    fn tree(states: &[(&str, State)]) -> Tree {
        let sessions = states
            .iter()
            .map(|(id, state)| session(id).cwd("/tmp").state(state.clone()));
        tsumugi_model::testing::tree().sessions(sessions).build()
    }

    #[test]
    fn only_a_session_that_starts_waiting_is_told_of() {
        let before = tree(&[("a", State::Working), ("b", State::Waiting(Wait::Input))]);
        let after = tree(&[
            ("a", State::Waiting(Wait::Permission)),
            ("b", State::Waiting(Wait::Input)),
            ("c", State::Waiting(Wait::Input)),
        ]);
        assert_eq!(
            newly_waiting(&before, &after, &|_| false),
            [
                ("a-name".to_string(), "permission prompt".to_string()),
                ("c-name".to_string(), "waiting for input".to_string()),
            ]
        );
        assert!(newly_waiting(&after, &after, &|_| false).is_empty());
        assert_eq!(
            newly_waiting(&before, &after, &|id| id == "a"),
            [("c-name".to_string(), "waiting for input".to_string())]
        );
    }
}
