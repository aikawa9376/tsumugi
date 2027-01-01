//! Each console ask checks the capability of its own connection.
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
        Ask::SendTerminalText { .. }
        | Ask::ReadTerminalScreen { .. }
        | Ask::SendTerminalKeys { .. } => Hello::supports_terminal_console,
        Ask::SendSessionText { .. } => Hello::supports_session_console_input,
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
    if ask.mutates() {
        manage::stamped(remote, identity, ask, check, still_current).await
    } else {
        manage::plain_within(remote, identity, ask, check, still_current, WAIT).await
    }
}
