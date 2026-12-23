//! Settling a lesson candidate over the paired route, asked only of a host
//! that itself advertised protocol version 82 (`LESSONS`), as a stamped
//! change.

use super::manage::{self, Sent};
use super::*;
use crate::lessons::LessonOutcome;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_lessons(version)
}

pub(crate) async fn settle(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> LessonOutcome {
    match manage::stamped(remote, identity, ask, supported, still_current).await {
        Sent::Unsupported => LessonOutcome::Unsupported,
        Sent::Answer(Answer::Kept { .. } | Answer::Done) => LessonOutcome::Settled,
        Sent::Answer(Answer::Failed { text }) => LessonOutcome::Refused { why: text },
        Sent::Answer(Answer::Unconfirmed { text }) => LessonOutcome::Failed { why: text },
        Sent::Answer(_) => LessonOutcome::Failed {
            why: "The work machine did not say whether the lesson was settled".into(),
        },
        Sent::Unsent(why) | Sent::Lost(why) => LessonOutcome::Failed { why },
    }
}
