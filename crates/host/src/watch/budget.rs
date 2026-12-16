//! Observe supervised sessions even when their details are closed.

use std::path::Path;

use tsumugi_model::{ConversationStats, Key, Session, State, Wait};
use tsumugi_protocol::{Event, Told};
use tsumugi_term::Input;

use super::Watched;
use crate::delegation::{Result, app};

/// Show a stopped budget as a wait for continuation; keep real dialogs
/// visible with the input and permissions the agent asks of the user.
pub(super) fn show(sessions: &mut [Session], budgets: crate::delegation::budget::Statuses) {
    for session in sessions {
        if matches!(session.state, State::Idle | State::Done | State::Background)
            && let Some(reason) = session
                .delegation
                .and_then(|id| budgets.get(&id))
                .and_then(Option::as_ref)
        {
            session.state = State::Waiting(Wait::Other(reason.clone()));
        }
    }
}

pub(crate) async fn observe(
    watched: &Watched,
    root: &Path,
    session: &Session,
    stats: ConversationStats,
    at_stop: bool,
) -> Result<bool> {
    let Some(id) = session.delegation else {
        return Ok(false);
    };
    let conversation = session.session_id.clone();
    let active = matches!(session.state, State::Working | State::Awaiting);
    let (reached, stopped) = app::with_store(root, move |store| {
        let reached = store.observe_budget(id, &conversation, &stats, at_stop || !active)?;
        Ok((reached, store.budget_stop(id)?.is_some()))
    })
    .await?;
    if let Some(reason) = reached {
        let text = format!("{}: {reason}", session.name);
        let windows = watched.host().windows();
        for window in windows {
            watched.tell(window, Event::Told(Told::Notice { text: text.clone() }));
        }
        watched.relist();

        // A Stop hook already leaves the agent at its input. While polling
        // only send Escape when the terminal still shows work, so we never
        // answer a dialog or erase a prompt the person is now typing.
        if !at_stop
            && active
            && let Some(terminal) = crate::sessions::id_of(&session.id)
        {
            let daemon = crate::daemon::daemon();
            let adapter = tsumugi_agents::adapter(session.agent);
            if let Ok(screen) = daemon.visible(terminal).await
                && !adapter.dialog_open(&screen)
                && adapter.screen_state(&screen) == Some(State::Working)
                && let Err(error) = daemon
                    .input(terminal, &[Input::Key(Key::new("Escape"))])
                    .await
            {
                tracing::warn!(%error, "cannot interrupt a session at its usage limit");
            }
        }
    }
    Ok(stopped)
}
