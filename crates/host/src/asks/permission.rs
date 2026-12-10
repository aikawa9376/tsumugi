//! Answering the permission dialog that a session of Claude Code waits on,
//! by pressing the key its dialog draws for the answer, once the screen showed
//! the dialog the request its hook told of is about.

use tsumugi_model::{Agent, State, Wait};
use tsumugi_protocol::{Answer, PermissionAnswer};

use crate::{daemon, permissions, sessions};

pub(super) async fn answer_permission(
    session: &str,
    agent: Agent,
    wait: u64,
    request: u64,
    answer: PermissionAnswer,
) -> Result<Answer, String> {
    if agent != Agent::Claude {
        return Err("only Claude Code's permission dialogs can be answered from a phone".into());
    }
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let listed = daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the request's session no longer exists")?;
    if actual.agent != agent {
        return Err("the answer's agent does not match the session".into());
    }
    if actual.rest.is_some() || actual.state != State::Waiting(Wait::Permission) {
        return Err("the session no longer asks for a permission".into());
    }
    if !crate::waits::permits(session, wait) {
        return Err("the session no longer waits for this answer".into());
    }
    let pending = permissions::live(session, &actual.state, false)
        .filter(|pending| pending.id == request)
        .ok_or("the request is no longer the session's; answer at a window")?;
    let lines = daemon::daemon()
        .visible(id)
        .await
        .map_err(|e| e.to_string())?;
    let dialog = permissions::confirm(&lines, &pending)
        .ok_or("the screen shows no dialog for this request; answer at a window")?;
    let steps = permissions::typing(answer, &pending, &dialog)?;
    // Taken before it is pressed, so a second answer to the same request is
    // refused however soon it follows.
    if permissions::take(session, request).is_none()
        || !crate::waits::take_permission(session, wait)
    {
        return Err("the session no longer waits for this answer".into());
    }
    match super::type_prompt(id, &steps).await {
        Ok(()) => Ok(Answer::Done),
        Err(text) => Ok(Answer::Unconfirmed { text }),
    }
}
