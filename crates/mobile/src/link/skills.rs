//! The skills asks over the paired route, strictly gated on the host
//! explicitly advertising protocol version 62 (`SKILLS`).

use super::manage::{self, Sent};
use super::*;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_skills(version)
}

/// Send a skills ask that is not a mutation.
pub(crate) async fn read(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    manage::plain(remote, identity, ask, supported, still_current).await
}

/// Send a skills ask that changes the work machine.
pub(crate) async fn change(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    manage::stamped(remote, identity, ask, supported, still_current).await
}
