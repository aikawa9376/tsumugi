//! Saving an issue on the work machine.

use tsumugi_model::NewLocalIssue;
use tsumugi_net::Remote;
use tsumugi_protocol::{Ask, RemoteInfo, Request};

use super::{apply, check_current, open_mutation, stamp, unknown};
use crate::reply::{Outcome, settled};

/// Save `issue` once, however often the same one is sent again: the work host
/// keeps what an id was first saved with, and refuses the id for any other
/// request. `Sent` says it was saved.
pub async fn create_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    issue: NewLocalIssue,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(Ask::CreateLocalIssue(issue)),
    };
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}
