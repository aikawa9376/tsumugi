//! Work-machine settings asks over the paired route, strictly gated on the
//! host explicitly advertising protocol version 104 (`PRESETS`).

use super::*;
use crate::settings::{MachineSettingsOutcome, MachineSettingsSnapshot};
use tsumugi_protocol::{Hello, MobileSettingsPatch};

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    version >= tsumugi_protocol::PRESETS && hello.supports_mobile_settings(version)
}

/// The connection to a host that speaks the settings asks, and whether it
/// also takes an effort (`MOBILE_EFFORT`, advertised explicitly).
async fn connection(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<Option<(Work, bool)>, String> {
    let (work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) {
        return Err("The work or terminal host changed".into());
    }
    let effort_editable = hello.supports_mobile_effort(work.version);
    Ok(supported(&hello, work.version).then_some((work, effort_editable)))
}

pub(crate) async fn read(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<Option<MachineSettingsSnapshot>, String> {
    let Some((mut work, effort_editable)) = connection(remote, identity).await? else {
        return Ok(None);
    };
    match work
        .ask(Ask::ReadMobileSettings)
        .await
        .map_err(|error| error.to_string())?
    {
        Answer::MobileSettings(snapshot) => Ok(Some(MachineSettingsSnapshot::of(
            *snapshot,
            effort_editable,
        ))),
        Answer::Failed { text } => Err(text),
        _ => Err("The work machine did not return its settings".into()),
    }
}

pub(crate) async fn patch(
    remote: &Remote,
    identity: &RemoteInfo,
    expected_revision: String,
    patch: MobileSettingsPatch,
    still_current: impl FnOnce() -> bool,
) -> MachineSettingsOutcome {
    let Some((mut work, effort_editable)) = (match connection(remote, identity).await {
        Ok(conn) => conn,
        Err(why) => return MachineSettingsOutcome::Failed { why },
    }) else {
        return MachineSettingsOutcome::Unsupported;
    };
    let epoch = match mutation_epoch(&mut work).await {
        Ok(epoch) => epoch,
        Err(error) => {
            return MachineSettingsOutcome::Failed {
                why: error.to_string(),
            };
        }
    };
    if !still_current() {
        return MachineSettingsOutcome::Failed {
            why: "The work machine disconnected before settings were sent".into(),
        };
    }
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(Ask::PatchMobileSettings {
            expected_revision,
            patch: Box::new(patch),
        }),
    };
    let outcome = match apply(&mut work, stamp(identity, epoch), request).await {
        Ok(status) => status,
        Err(error) => {
            return MachineSettingsOutcome::Unknown {
                why: format!("The save may have reached the work machine: {error}"),
            };
        }
    };
    match outcome {
        MutationState::Result { answer } => match *answer {
            Answer::MobileSettingsSaved(snapshot) => MachineSettingsOutcome::Saved {
                snapshot: MachineSettingsSnapshot::of(*snapshot, effort_editable),
            },
            Answer::MobileSettingsConflict { message, current } => {
                MachineSettingsOutcome::Conflict {
                    why: message,
                    current: MachineSettingsSnapshot::of(*current, effort_editable),
                }
            }
            Answer::Failed { text } => MachineSettingsOutcome::Failed { why: text },
            Answer::Unconfirmed { text } => MachineSettingsOutcome::Unknown { why: text },
            _ => MachineSettingsOutcome::Unknown {
                why: "The work machine did not confirm whether the settings were saved".into(),
            },
        },
        MutationState::Rejected { text } => MachineSettingsOutcome::Failed { why: text },
        MutationState::Full => MachineSettingsOutcome::Failed {
            why: "The work machine is busy; try saving again".into(),
        },
        MutationState::Retired
        | MutationState::Unknown
        | MutationState::Accepted
        | MutationState::Conflict => MachineSettingsOutcome::Unknown {
            why: "The work machine did not confirm whether the settings were saved".into(),
        },
    }
}
