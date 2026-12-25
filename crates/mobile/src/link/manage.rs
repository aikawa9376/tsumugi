//! Asks of the Settings pages that manage the work machine's skills and MCP
//! servers, which both are gated on the host explicitly advertising the
//! protocol version that added them.
//!
//! A read or an ask that is not a mutation is sent as it is. A change that is
//! a mutation is sent stamped, so a reconnect cannot apply it twice. Neither
//! keeps what it sent: the request of a save holds secret values, and this
//! module never formats an ask.

use super::*;

/// How long an ask that makes the work host read the network has.
const SLOW: Duration = Duration::from_secs(60);

/// What came of sending an ask.
#[derive(Debug)]
pub(crate) enum Sent {
    /// The work host does not advertise the asks; none was sent.
    Unsupported,
    /// Nothing reached the work host, and why.
    Unsent(String),
    /// The ask may have reached the work host, and its answer was lost.
    Lost(String),
    Answer(Answer),
}

/// The pages' asks are sent only to the host that was paired.
async fn connection(
    remote: &Remote,
    identity: &RemoteInfo,
    supported: fn(&Hello, Version) -> bool,
) -> Result<Option<Work>, String> {
    let (work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) {
        return Err("The work or terminal host changed".into());
    }
    Ok(supported(&hello, work.version).then_some(work))
}

/// Send `ask`, which is not a mutation, and take the answer. `still_current`
/// is asked once the work host was reached, just before the ask goes.
pub(crate) async fn plain(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    supported: fn(&Hello, Version) -> bool,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    plain_within(remote, identity, ask, supported, still_current, SLOW).await
}

/// [`plain`], giving the work host `timeout` to answer.
pub(crate) async fn plain_within(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    supported: fn(&Hello, Version) -> bool,
    still_current: impl FnOnce() -> bool,
    timeout: Duration,
) -> Sent {
    debug_assert!(!ask.mutates());
    let mut work = match connection(remote, identity, supported).await {
        Ok(Some(work)) => work,
        Ok(None) => return Sent::Unsupported,
        Err(why) => return Sent::Unsent(why),
    };
    if !still_current() {
        return Sent::Unsent("The connection changed before the request was sent".into());
    }
    match work.ask_with_timeout(ask, timeout).await {
        Ok(answer) => Sent::Answer(answer),
        Err(error) => Sent::Lost(format!("The work machine did not confirm it: {error}")),
    }
}

/// Send `ask`, which is a mutation, stamped so that it applies once.
pub(crate) async fn stamped(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    supported: fn(&Hello, Version) -> bool,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    debug_assert!(ask.mutates());
    let mut work = match connection(remote, identity, supported).await {
        Ok(Some(work)) => work,
        Ok(None) => return Sent::Unsupported,
        Err(why) => return Sent::Unsent(why),
    };
    let epoch = match mutation_epoch(&mut work).await {
        Ok(epoch) => epoch,
        Err(error) => return Sent::Unsent(error.to_string()),
    };
    if !still_current() {
        return Sent::Unsent("The connection changed before the request was sent".into());
    }
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(ask),
    };
    match apply(&mut work, stamp(identity, epoch), request).await {
        Ok(MutationState::Result { answer }) => Sent::Answer(*answer),
        Ok(MutationState::Rejected { text }) => Sent::Unsent(text),
        Ok(MutationState::Full) => {
            Sent::Unsent("The work machine is busy; try again in a moment".into())
        }
        Ok(
            MutationState::Retired
            | MutationState::Unknown
            | MutationState::Accepted
            | MutationState::Conflict,
        ) => Sent::Lost("The work machine did not confirm whether it was done".into()),
        Err(error) => Sent::Lost(format!(
            "The request may have reached the work machine: {error}"
        )),
    }
}
