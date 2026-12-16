//! Requests for the selected session's review on the paired work route.

use tsumugi_model::review::{Anchor, Change, NewComment, Viewed};
use tsumugi_protocol::{MobileReviewRead, REVIEW_MOBILE, ReviewScope};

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

/// One of the resume asks: the three reads go as they are, the move and the
/// confirmation stamped so that a reconnect cannot apply them twice. Nothing
/// is sent to a host that did not advertise 66.
pub(crate) async fn resume(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    if ask.mutates() {
        manage::stamped(remote, identity, ask, resume_supported, still_current).await
    } else {
        manage::plain(remote, identity, ask, resume_supported, still_current).await
    }
}

async fn connection(remote: &Remote, identity: &RemoteInfo) -> Result<Work, LinkError> {
    let (work, hello) = Work::open(remote).await?;
    if !same_hosts(&hello, identity) {
        return Err(LinkError::Lost("The work or terminal host changed".into()));
    }
    if !supported(work.version) {
        return Err(LinkError::HostTooOld);
    }
    Ok(work)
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

fn read(session: &str, read: MobileReviewRead) -> Ask {
    Ask::ReadMobileReview {
        session: session.to_owned(),
        read,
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
    match answer(&mut work, read(session, MobileReviewRead::Count)).await? {
        Answer::MobileReviewCount { count } => Ok(count),
        _ => Err("The work machine did not return a changed file count".into()),
    }
}

pub(crate) async fn overview(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
) -> Result<ReviewSnapshot, String> {
    let mut work = connection(remote, identity)
        .await
        .map_err(|e| e.to_string())?;
    let Answer::MobileReviewOverview { overview } =
        answer(&mut work, read(session, MobileReviewRead::Overview)).await?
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
    Ok(review::snapshot(*overview, guide, comments, &marks))
}

pub(crate) async fn patch(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    scope: ReviewScope,
    path: String,
) -> Result<ReviewPatch, String> {
    let mut work = connection(remote, identity)
        .await
        .map_err(|e| e.to_string())?;
    let read = read(
        session,
        MobileReviewRead::File {
            scope,
            path: path.clone(),
        },
    );
    let Answer::MobileReviewPatch { patch } = answer(&mut work, read).await? else {
        return Err("The work machine did not return the file's line diff".into());
    };
    Ok(review::file(&path, &patch.lines, patch.words))
}

fn change(session: String, scope: ReviewScope, action: ReviewAction) -> Ask {
    let worktree = scope.worktree.clone();
    match action {
        ReviewAction::Generate => Ask::StartMobileReviewGuide { session, scope },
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
        },
    }
}

pub(crate) async fn mutate(
    remote: &Remote,
    identity: &RemoteInfo,
    session: String,
    scope: ReviewScope,
    action: ReviewAction,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let asked = async {
        let mut work = connection(remote, identity).await.map_err(not_sent)?;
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
            ask: Box::new(change(session, scope, action)),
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
