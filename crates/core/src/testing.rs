//! What the window's tests start from: sessions as the window's tests name
//! them, the host's first listing of them, and the messages that show a tab.
//!
//! The work itself is built with `tsumugi_model::testing` and
//! `tsumugi_protocol::testing`; this adds only what the window's tests share
//! on top.

pub use tsumugi_model::testing::{SessionBuilder, shell, worktree};
use tsumugi_model::{EnvironmentId, Session};
pub use tsumugi_protocol::testing::{
    ListedBuilder, PatchBuilder, REPO, SnapshotBuilder, listed, patch, snapshot,
};

use crate::content::Tab;
use crate::msg::Msg;
use crate::tree::Place;

/// A session tsumugi runs in a worktree of its own under [`REPO`], named
/// unlike its id so a test sees which of the two the window shows.
pub fn session(id: &str) -> SessionBuilder {
    tsumugi_model::testing::session(id)
        .name(format!("{id}-name"))
        .cwd(format!("{REPO}/{id}"))
}

/// The host's first word, listing `sessions` and no shells, from a host that
/// judges which turns that ended wait for a reply and finds none: a session
/// that is done has only reported, until a test says otherwise with
/// [`replying`].
pub fn listing<S: Into<Session>>(sessions: impl IntoIterator<Item = S>) -> SnapshotBuilder {
    snapshot()
        .with(|w| w.tree.replies = Some(Default::default()))
        .listed(listed().sessions(sessions))
}

/// `snapshot` with the host judging that the turns that ended of `ids` wait
/// for the user's reply.
pub fn replying(snapshot: SnapshotBuilder, ids: &[&str]) -> SnapshotBuilder {
    let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    snapshot.with(move |w| w.tree.replies = Some(ids.into_iter().collect()))
}

/// Show `thing` in the focused window, wherever the tree stands.
pub fn show(thing: Tab) -> Msg {
    Msg::Show {
        thing,
        place: None,
        how: None,
    }
}

/// Show `thing` with the tree's cursor at the worktree `worktree`.
pub fn show_in(thing: Tab, worktree: &str) -> Msg {
    Msg::Show {
        thing,
        place: Some(Place::at(&here(), worktree)),
        how: None,
    }
}

/// The environment a test's window is in: that of a window opened without
/// one.
pub fn here() -> EnvironmentId {
    EnvironmentId::unbound()
}

pub fn session_tab(id: &str) -> Tab {
    Tab::Session(here(), id.into())
}

/// An environment a test's window shows beside its own.
pub fn there() -> EnvironmentId {
    EnvironmentId::new("there")
}

/// The window shows `there()` too, called "There", whose host lists
/// `sessions`.
pub fn shows_there<S: Into<Session>>(
    run: crate::scenario::Scenario,
    sessions: impl IntoIterator<Item = S>,
) -> crate::scenario::Scenario {
    run.send(Msg::EnvironmentOpened {
        environment: there(),
        name: "There".into(),
    })
    .event_from(there(), listing(sessions))
}

pub fn open_issue(id: &str, dir: &str) -> tsumugi_model::LocalIssue {
    tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: id.into(),
        dir: dir.into(),
        title: id.into(),
        body: String::new(),
        state: tsumugi_model::LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    }
}
