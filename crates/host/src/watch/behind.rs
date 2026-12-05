//! What each session's transcript tells, followed from one read of the
//! sessions to the next: whether a subagent still runs, and whether a question
//! waits for the user's answer.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use tsumugi_agents::{Followed, WorkBehind};
use tsumugi_model::Session;

/// A session's follower, with the conversation it follows: the session
/// may go on in another.
type Held = (String, Box<dyn WorkBehind>);

/// The follower of each session, by its id in the terminal host.
static HELD: LazyLock<Mutex<HashMap<u128, Held>>> = LazyLock::new(Default::default);

/// What the transcript of the session `id`, listed as `session`, tells: a
/// subagent it started still runs, a question it asked has no answer yet;
/// nothing for one whose agent writes none of it down.
pub(crate) async fn follow(id: u128, session: &Session) -> Followed {
    if session.session_id.is_empty() {
        return Followed::default();
    }
    let held = HELD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
        .filter(|(conversation, _)| *conversation == session.session_id);
    let follower = match held {
        Some((_, follower)) => follower,
        None => {
            let Ok(context) = crate::programs::of_session(session).await else {
                return Followed::default();
            };
            let Some(follower) = tsumugi_agents::adapter(session.agent).work_behind(
                &context,
                &crate::paths::home(),
                session,
            ) else {
                return Followed::default();
            };
            follower
        }
    };
    let Ok((follower, followed)) = crate::environment::spawn_blocking(move || {
        let mut follower = follower;
        let followed = follower.follow();
        (follower, followed)
    })
    .await
    else {
        return Followed::default();
    };
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, (session.session_id.clone(), follower));
    followed
}

/// Forgets every session but those `kept`.
pub(crate) fn keep_only(kept: &[u128]) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|id, _| kept.contains(id));
}
