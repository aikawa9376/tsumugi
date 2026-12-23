//! The ask that corrects dictated words over the paired route, strictly gated
//! on the host explicitly advertising protocol version 79 (`VOICE_INPUT`). It
//! is not a mutation: it is sent as it is and never sent again.

use super::manage::{self, Sent};
use super::*;

/// How long the answer may take: the work host gives up on the model after 45
/// seconds and says so.
const WAIT: Duration = Duration::from_secs(50);

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_voice_input(version)
}

pub(crate) async fn refine(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    manage::plain_within(remote, identity, ask, supported, still_current, WAIT).await
}
