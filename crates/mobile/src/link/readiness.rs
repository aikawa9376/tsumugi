//! A worktree's or a task folder's merge readiness over the paired route,
//! strictly gated on the host explicitly advertising protocol version 58
//! (`MOBILE_READINESS`). The host judges; nothing here decides a row.

use super::*;
use crate::readiness::ReadinessOutcome;
use tsumugi_protocol::Hello;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_mobile_readiness(version)
}

/// What the host says of `path`'s readiness. A host that does not advertise
/// the ask is not sent it.
pub(crate) async fn read(remote: &Remote, identity: &RemoteInfo, path: &str) -> ReadinessOutcome {
    let (mut work, hello) = match Work::open_ask(remote).await {
        Ok(opened) => opened,
        Err(error) => {
            return ReadinessOutcome::Failed {
                why: error.to_string(),
            };
        }
    };
    if !same_hosts(&hello, identity) {
        return ReadinessOutcome::Failed {
            why: "The work or terminal host changed".into(),
        };
    }
    if !supported(&hello, work.version) {
        return ReadinessOutcome::Unsupported;
    }
    let ask = Ask::ReadMobileReadiness { path: path.into() };
    match work.ask(ask).await {
        Ok(Answer::MobileReadiness(readiness)) => ReadinessOutcome::Read {
            snapshot: (*readiness).into(),
        },
        Ok(Answer::Failed { text }) => ReadinessOutcome::Failed { why: text },
        Ok(_) => ReadinessOutcome::Failed {
            why: "The work machine did not return its merge readiness".into(),
        },
        Err(error) => ReadinessOutcome::Failed {
            why: error.to_string(),
        },
    }
}
