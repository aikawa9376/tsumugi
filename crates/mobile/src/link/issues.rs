//! Saving an issue on the work machine, and changing one that is still open.

use std::path::PathBuf;

use tsumugi_model::references::with_references;
use tsumugi_model::{NewLocalIssue, Priority};
use tsumugi_net::Remote;
use tsumugi_protocol::{Ask, ISSUE_DONE, ISSUE_HIDE, RemoteInfo, Request};

use super::{
    apply, check_current, check_files, keep_files, keep_image, not_sent, open_mutation,
    open_mutation_hello, stamp, unknown,
};
use crate::issues::{IssueMove, IssuePriority};
use crate::reply::{Outcome, settled};
use crate::{PromptFile, PromptImage};

/// Save `issue` once, however often the same one is sent again: the work host
/// keeps what an id was first saved with, and refuses the id for any other
/// request. `images` are kept on the work machine first, each confirmed, and
/// their paths are named below the issue's words, followed by those of `files`,
/// kept to outlast the issue's request. `Sent` says it was saved.
pub async fn create_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    mut issue: NewLocalIssue,
    images: &[PromptImage],
    files: &[PromptFile],
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_files(work.version, files)?;
        let mut paths = keep_images(&mut work, identity, epoch, images).await?;
        paths.extend(keep_files(&mut work, identity, epoch, files, true).await?);
        issue.body = with_references(&issue.body, &paths);
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::CreateLocalIssue(issue)),
        };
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

/// Give the issue `id` the title and words given, with the paths of `images`,
/// kept first, named below the words. Setting the same words twice leaves
/// them as one setting does, so asking again is safe.
#[allow(clippy::too_many_arguments)]
pub async fn edit_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    id: &str,
    title: String,
    body: String,
    images: &[PromptImage],
    files: &[PromptFile],
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_files(work.version, files)?;
        let mut paths = keep_images(&mut work, identity, epoch, images).await?;
        paths.extend(keep_files(&mut work, identity, epoch, files, true).await?);
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::EditLocalIssue {
                id: id.into(),
                title: Some(title),
                body: Some(with_references(&body, &paths)),
            }),
        };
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

/// Take the issue `id` off the lists, or with `hidden` false put it back. A
/// work host older than [`ISSUE_HIDE`] has no ask for it and is not asked.
/// Doing it twice leaves the issue as doing it once does, so asking again is
/// safe.
pub async fn hide_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    id: &str,
    hidden: bool,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        if work.version < ISSUE_HIDE {
            return Err(not_sent(
                "the work machine is too old to take an issue off the list; update it",
            ));
        }
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::HideLocalIssue {
                id: id.into(),
                hidden,
            }),
        };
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

/// Move the issue `id` to the state `to` names, by the work host's own ask for
/// it. Marking done has an ask only a work host that speaks [`ISSUE_DONE`]
/// knows, so an older one is not asked; the others are as old as the phone.
/// An issue already moved is refused when asked again, which the sheet says.
pub async fn move_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    id: &str,
    to: IssueMove,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let id = id.to_owned();
        let ask = match to {
            IssueMove::Done if work.version < ISSUE_DONE => {
                return Err(not_sent(
                    "the work machine is too old to mark an issue done; update it",
                ));
            }
            IssueMove::Done => Ask::DoneLocalIssue { id },
            IssueMove::Close => Ask::CloseLocalIssue { id },
            IssueMove::Reopen => Ask::ReopenLocalIssue { id },
            IssueMove::Cancel => Ask::CancelLocalIssue { id },
        };
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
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

/// Give the issue `id` the priority `priority` names, leaving what it follows
/// as it is: `after` is none, which the work host reads as no change. Every
/// work host that takes issues from the phone knows the ask, and setting the
/// same priority twice leaves it as once does, so asking again is safe.
pub async fn order_issue(
    remote: &Remote,
    identity: &RemoteInfo,
    id: &str,
    priority: IssuePriority,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::OrderLocalIssue {
                id: id.into(),
                priority: Some(Priority::from(priority)),
                after: None,
                expected_after: None,
            }),
        };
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

/// Replace the issues the issue `id` follows with `after`, ids, leaving its
/// priority as it is: `priority` is none, which the work host reads as no
/// change. `expected_after` is the ids the person was looking at, which the work
/// host compares as a set with its own list and refuses the save on a
/// difference, saving nothing, with the reason `Refused` carries. An empty
/// `after` frees the issue. A work host that does not advertise
/// [`tsumugi_protocol::ISSUE_AFTER_EDIT`] would ignore `expected_after` and save unchecked, so
/// it is not asked. An answer that did not come back is `Unknown`, never
/// `Sent`; asking again with the same lists is safe, and is refused as changed
/// elsewhere when the first was saved after all.
pub async fn set_predecessors(
    remote: &Remote,
    identity: &RemoteInfo,
    id: &str,
    after: Vec<String>,
    expected_after: Vec<String>,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !hello.supports_issue_after_edit(work.version) {
            return Err(not_sent(
                "the work machine is too old to edit predecessors; update it",
            ));
        }
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::OrderLocalIssue {
                id: id.into(),
                priority: None,
                after: Some(after),
                expected_after: Some(expected_after),
            }),
        };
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

async fn keep_images(
    work: &mut super::Work,
    identity: &RemoteInfo,
    epoch: u64,
    images: &[PromptImage],
) -> Result<Vec<PathBuf>, Outcome> {
    let mut paths = Vec::with_capacity(images.len());
    for image in images {
        paths.push(keep_image(work, stamp(identity, epoch), &image.mime, &image.bytes).await?);
    }
    Ok(paths)
}
