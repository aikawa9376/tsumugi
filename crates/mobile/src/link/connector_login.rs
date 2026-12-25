//! Signing a bot in to a connector over the paired route, strictly gated on
//! the host explicitly advertising protocol version 59 (`BOT_CONNECTOR_LOGIN`).
//! The asks are not mutations: a mutation would be journaled, with the
//! client's secret in it.

use super::*;
use tsumugi_protocol::Hello;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_bot_connector_login(version)
}

/// The host's answer to `ask`, or why none was had. A host that does not
/// advertise the asks is not sent them.
pub(crate) async fn run(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Result<Answer, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) || !still_current() {
        return Err("The bot or connection changed before signing in".into());
    }
    if !supported(&hello, work.version) {
        return Err(crate::connector_login::TOO_OLD.into());
    }
    work.ask(ask)
        .await
        .map_err(|error| format!("The work machine did not confirm it: {error}"))
}
