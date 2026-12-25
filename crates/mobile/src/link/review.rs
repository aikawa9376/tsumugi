//! Requests for the selected session's review on the paired work route.

use tsumugi_model::review::{Anchor, Change, NewComment, Viewed};
use tsumugi_protocol::{MobileReviewRead, REVIEW_MOBILE, ReviewRange, ReviewScope};

use super::manage::{self, Sent};
use super::*;
use crate::review::{self, ReviewAction, ReviewPatch, ReviewSnapshot};

const READ_REVIEW: Duration = Duration::from_secs(30);

pub(super) fn supported(version: Version) -> bool {
    version >= REVIEW_MOBILE
}

/// The resume asks need the work host to have advertised version 66 as well
/// as negotiated it, which is also why a host without it is sent none.
pub(super) fn resume_supported(hello: &Hello, version: Version) -> bool {
    supported(version) && hello.supports_review_resume(version)
}

/// The range asks need the work host to have advertised version 70 as well as
/// negotiated it: one that did not would answer the default change to them.
pub(super) fn scope_supported(hello: &Hello, version: Version) -> bool {
    supported(version) && hello.supports_review_scope(version)
}

/// The resume asks of a review read as its uncommitted changes alone need both.
fn resume_scope_supported(hello: &Hello, version: Version) -> bool {
    resume_supported(hello, version) && scope_supported(hello, version)
}

const NO_RANGE: &str = "The work machine cannot read a review's uncommitted changes alone. \
    Update it to switch the range";

/// One of the resume asks: the three reads go as they are, the move and the
/// confirmation stamped so that a reconnect cannot apply them twice. Nothing
/// is sent to a host that did not advertise 66.
pub(crate) async fn resume(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    let supported = if ask.review_range().is_default() {
        resume_supported
    } else {
        resume_scope_supported
    };
    if ask.mutates() {
        manage::stamped(remote, identity, ask, supported, still_current).await
    } else {
        manage::plain(remote, identity, ask, supported, still_current).await
    }
}

async fn connection(remote: &Remote, identity: &RemoteInfo) -> Result<Work, LinkError> {
    Ok(connect(remote, identity).await?.0)
}

async fn connect(remote: &Remote, identity: &RemoteInfo) -> Result<(Work, Hello), LinkError> {
    let (work, hello) = Work::open_ask(remote).await?;
    if !same_hosts(&hello, identity) {
        return Err(LinkError::Lost("The work or terminal host changed".into()));
    }
    if !supported(work.version) {
        return Err(LinkError::HostTooOld);
    }
    Ok((work, hello))
}

/// The connection to read or change a review of `range`, and whether the work
/// host reads ranges. A range other than the default is sent to none that
/// does not.
async fn connection_for(
    remote: &Remote,
    identity: &RemoteInfo,
    range: ReviewRange,
) -> Result<(Work, bool), String> {
    let (work, hello) = connect(remote, identity).await.map_err(|e| e.to_string())?;
    let ranged = scope_supported(&hello, work.version);
    if !ranged && !range.is_default() {
        return Err(NO_RANGE.into());
    }
    Ok((work, ranged))
}

async fn answer(work: &mut Work, ask: Ask) -> Result<Answer, String> {
    let answer = work
        .ask_with_timeout(ask, READ_REVIEW)
        .await
        .map_err(|e| e.to_string())?;
    match answer {
        Answer::Failed { text } => Err(text),
        answer => Ok(answer),
    }
}

fn read(session: &str, read: MobileReviewRead, range: ReviewRange) -> Ask {
    Ask::ReadMobileReview {
        session: session.to_owned(),
        read,
        range,
    }
}

pub(crate) async fn count(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
) -> Result<Option<u32>, String> {
    let mut work = connection(remote, identity)
        .await
        .map_err(|e| e.to_string())?;
    match answer(
        &mut work,
        read(session, MobileReviewRead::Count, ReviewRange::Worktree),
    )
    .await?
    {
        Answer::MobileReviewCount { count } => Ok(count),
        _ => Err("The work machine did not return a changed file count".into()),
    }
}

pub(crate) async fn overview(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    range: ReviewRange,
) -> Result<ReviewSnapshot, String> {
    let (mut work, ranged) = connection_for(remote, identity, range).await?;
    let Answer::MobileReviewOverview { overview } =
        answer(&mut work, read(session, MobileReviewRead::Overview, range)).await?
    else {
        return Err("The work machine did not return a review overview".into());
    };
    let worktree = overview.scope.worktree.clone();
    let Answer::ReviewGuide { guide } = answer(
        &mut work,
        Ask::ReviewGuide {
            worktree: worktree.clone(),
            rev: overview.scope.rev.clone(),
        },
    )
    .await?
    else {
        return Err("The work machine did not return a review guide".into());
    };
    let Answer::Review { comments } = answer(
        &mut work,
        Ask::Review {
            worktree: worktree.clone(),
        },
    )
    .await?
    else {
        return Err("The work machine did not return review comments".into());
    };
    let Answer::Viewed { marks } = answer(&mut work, Ask::Viewed { worktree }).await? else {
        return Err("The work machine did not return Viewed marks".into());
    };
    Ok(review::snapshot(*overview, guide, comments, &marks, ranged))
}

pub(crate) async fn patch(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    scope: ReviewScope,
    range: ReviewRange,
    path: String,
) -> Result<ReviewPatch, String> {
    let (mut work, _) = connection_for(remote, identity, range).await?;
    let read = read(
        session,
        MobileReviewRead::File {
            scope,
            path: path.clone(),
        },
        range,
    );
    let Answer::MobileReviewPatch { patch } = answer(&mut work, read).await? else {
        return Err("The work machine did not return the file's line diff".into());
    };
    Ok(review::file(&path, &patch.lines, patch.words))
}

fn change(session: String, scope: ReviewScope, range: ReviewRange, action: ReviewAction) -> Ask {
    let worktree = scope.worktree.clone();
    match action {
        ReviewAction::Generate => Ask::StartMobileReviewGuide {
            session,
            scope,
            range,
        },
        ReviewAction::Add {
            path,
            side,
            line,
            quoted,
            text,
        } => Ask::ChangeReview {
            worktree,
            change: Box::new(Change::Add(NewComment {
                rev: scope.rev,
                anchor: Anchor {
                    path,
                    side: side.into(),
                    start: line,
                    end: line,
                },
                quoted: vec![quoted],
                text,
                author: None,
            })),
        },
        ReviewAction::Delete { id } => Ask::ChangeReview {
            worktree,
            change: Box::new(Change::Remove { id }),
        },
        ReviewAction::SetViewed { file, viewed } => Ask::MarkViewed {
            worktree,
            mark: Viewed {
                rev: scope.rev,
                path: file.path,
                digest: file.digest,
            },
            viewed,
        },
        ReviewAction::Send { preview } => Ask::SendMobileReview {
            session,
            scope,
            preview,
            range,
        },
    }
}

pub(crate) async fn mutate(
    remote: &Remote,
    identity: &RemoteInfo,
    session: String,
    scope: ReviewScope,
    range: ReviewRange,
    action: ReviewAction,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let asked = async {
        let (mut work, _) = connection_for(remote, identity, range)
            .await
            .map_err(not_sent)?;
        let Answer::MutationEpoch { epoch } =
            work.ask(Ask::MutationEpoch).await.map_err(not_sent)?
        else {
            return Err(not_sent(
                "The work machine takes no review changes from a phone",
            ));
        };
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 0,
            ask: Box::new(change(session, scope, range, action)),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match asked {
        Ok(MutationState::Result { answer })
            if matches!(*answer, Answer::Review { .. } | Answer::Viewed { .. }) =>
        {
            Outcome::Sent
        }
        Ok(state) => settled(state),
        Err(outcome) => outcome,
    }
}
