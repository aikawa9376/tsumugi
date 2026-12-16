//! The asks that pause a session and read its console over the paired route,
//! strictly gated on the host explicitly advertising protocol version 69
//! (`SESSION_CONSOLE`).
//!
//! None is a mutation: each acts on the console as it is now, so each is sent
//! as it is and never kept to be sent again.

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
    manage::plain_within(remote, identity, ask, supported, still_current, WAIT).await
}
