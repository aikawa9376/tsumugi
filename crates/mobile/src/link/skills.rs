//! The skills asks over the paired route, strictly gated on the host
//! explicitly advertising protocol version 62 (`SKILLS`).

use super::manage::{self, Sent};
use super::*;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_skills(version)
}

pub(super) fn updates_supported(hello: &Hello, version: Version) -> bool {
    let updates = tsumugi_protocol::SKILL_UPDATES;
    supported(hello, version) && version >= updates && hello.speaks.contains(&updates)
}

fn gate(ask: &Ask) -> fn(&Hello, Version) -> bool {
    match ask {
        Ask::CheckSkillUpdate { .. } => updates_supported,
        Ask::InstallExternalSkill { token, .. } if token.update.is_some() => updates_supported,
        _ => supported,
    }
}

/// Send a skills ask that is not a mutation.
pub(crate) async fn read(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    let supports = gate(&ask);
    manage::plain(remote, identity, ask, supports, still_current).await
}

/// Send a skills ask that changes the work machine.
pub(crate) async fn change(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    let supports = gate(&ask);
    manage::stamped(remote, identity, ask, supports, still_current).await
}
