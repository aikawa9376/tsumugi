//! The asks that pause a session and read its console over the paired route,
//! strictly gated on the host explicitly advertising protocol version 69
//! (`SESSION_CONSOLE`).
//!
//! A paste can submit a command, so it needs a mutation stamp.

use super::manage::{self, Sent};
use super::*;

/// How long the work host has to answer one of the asks, which only touch its
/// console.
const WAIT: Duration = Duration::from_secs(10);

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_session_console(version)
}

/// Send one console ask.
pub(crate) async fn send(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    let check: fn(&Hello, Version) -> bool = match &ask {
        Ask::SendSessionText { .. } => {
            return manage::stamped(
                remote,
                identity,
                ask,
                Hello::supports_session_console_input,
                still_current,
            )
            .await;
        }
        Ask::SendSessionKeys { keys, .. }
            if keys
                .iter()
                .copied()
                .any(crate::console::needs_console_input) =>
        {
            Hello::supports_session_console_input
        }
        _ => supported,
    };
    manage::plain_within(remote, identity, ask, check, still_current, WAIT).await
}
