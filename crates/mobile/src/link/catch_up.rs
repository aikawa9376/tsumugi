//! Catch Up asks use the paired route and the negotiated capability of the
//! connection carrying the ask, including the one carrying the stamped ACK.

use super::*;
use tsumugi_model::catch_up::{Acknowledged, Snapshot};
use tsumugi_protocol::Hello;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_catch_up(version)
}

async fn connection(remote: &Remote, identity: &RemoteInfo) -> Result<Option<Work>, String> {
    let (work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) {
        return Err("The work or terminal host changed".into());
    }
    Ok(supported(&hello, work.version).then_some(work))
}

pub(crate) async fn read(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<Option<Snapshot>, String> {
    let Some(mut work) = connection(remote, identity).await? else {
        return Ok(None);
    };
    match work
        .ask(Ask::ReadCatchUp)
        .await
        .map_err(|error| error.to_string())?
    {
        Answer::CatchUp(snapshot) => Ok(Some(snapshot)),
        Answer::Failed { text } => Err(text),
        _ => Err("The work host did not return a Catch Up snapshot".into()),
    }
}

pub(crate) async fn acknowledge(
    remote: &Remote,
    identity: &RemoteInfo,
    through: u64,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Acknowledged>, String> {
    let Some(mut work) = connection(remote, identity).await? else {
        return Ok(None);
    };
    let epoch = mutation_epoch(&mut work)
        .await
        .map_err(|error| error.to_string())?;
    if !still_current() {
        return Err("The work machine disconnected before acknowledgment was sent".into());
    }
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(Ask::AcknowledgeCatchUp { through }),
    };
    let outcome = apply(&mut work, stamp(identity, epoch), request)
        .await
        .map_err(|error| format!("Acknowledgment was unconfirmed: {error}"))?;
    match outcome {
        MutationState::Result { answer } => match *answer {
            Answer::CatchUpAcknowledged(ack) => Ok(Some(ack)),
            Answer::Failed { text } => Err(text),
            _ => Err("The work host returned an unexpected acknowledgment reply".into()),
        },
        MutationState::Rejected { text } => Err(text),
        _ => Err("The work host did not confirm acknowledgment".into()),
    }
}
