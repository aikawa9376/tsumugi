//! The selected session's review as read by the phone.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use tsumugi_model::repository::{Change, DiffLine, Listing, Rev, Spot};
use tsumugi_model::{AiAction, Session, Worktree, review};
use tsumugi_protocol::{
    Answer, MobileReviewFile, MobileReviewGeneration, MobileReviewOverview, MobileReviewPatch,
    MobileReviewRead, ReviewRange, ReviewScope,
};

use crate::asks::blocking;
use crate::watch::Watched;

type Generations = HashMap<(PathBuf, Rev), MobileReviewGeneration>;
static GENERATING: LazyLock<Mutex<Generations>> = LazyLock::new(Mutex::default);

fn selected(watched: &Watched, id: &str) -> Result<Session, String> {
    watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| "The review session is no longer listed".into())
}

/// The change of `worktree` read as `range`, with what its own change is
/// compared with, which the uncommitted changes alone leave unsaid.
async fn reading(worktree: &Worktree, range: ReviewRange) -> (ReviewScope, Option<String>) {
    let basis = tsumugi_vcs::branch::basis(&worktree.path).await;
    let rev = match range {
        ReviewRange::Worktree => basis.rev,
        ReviewRange::Uncommitted => tsumugi_vcs::branch::Basis::uncommitted().rev,
    };
    let scope = ReviewScope {
        worktree: worktree.path.clone(),
        rev,
    };
    (scope, basis.base)
}

async fn scope(worktree: &Worktree, range: ReviewRange) -> ReviewScope {
    reading(worktree, range).await.0
}

async fn check(
    session: &Session,
    expected: &ReviewScope,
    range: ReviewRange,
) -> Result<Worktree, String> {
    let worktree = tsumugi_vcs::inspect(&session.cwd)
        .await
        .ok_or("The session is in no Git worktree")?;
    still(&worktree, expected, range).await?;
    Ok(worktree)
}

/// Whether the change of `worktree` read as `range` is still `expected`.
async fn still(
    worktree: &Worktree,
    expected: &ReviewScope,
    range: ReviewRange,
) -> Result<(), String> {
    if scope(worktree, range).await != *expected {
        return Err("The session's change moved. Reload the review to continue".into());
    }
    Ok(())
}

async fn listing(scope: &ReviewScope, spot: Spot) -> Result<Listing, String> {
    crate::details::load(spot, &scope.worktree).await.listing
}

async fn files(scope: &ReviewScope) -> Result<Vec<Change>, String> {
    match listing(scope, Spot::Files(scope.rev.clone())).await? {
        Listing::Files(files) => Ok(files),
        _ => Err("The repository did not return changed files".into()),
    }
}

pub(crate) async fn read(
    watched: &Watched,
    session: &str,
    read: MobileReviewRead,
    range: ReviewRange,
) -> Result<Answer, String> {
    let session = selected(watched, session)?;
    let Some(worktree) = tsumugi_vcs::inspect(&session.cwd).await else {
        return match read {
            MobileReviewRead::Count => Ok(Answer::MobileReviewCount { count: None }),
            _ => Err("The session is in no Git worktree".into()),
        };
    };
    // The count on the session's tab is of the default change, whatever the
    // review is read as.
    if matches!(read, MobileReviewRead::Count) {
        return Ok(Answer::MobileReviewCount {
            count: Some(
                files(&scope(&worktree, ReviewRange::Worktree).await)
                    .await?
                    .len() as u32,
            ),
        });
    }
    let (scope, worktree_base) = reading(&worktree, range).await;
    match read {
        MobileReviewRead::Count => unreachable!("answered above"),
        MobileReviewRead::Overview => {
            let base = match &scope.rev {
                Rev::Base(base) => Some(base.as_str()),
                _ => None,
            };
            let (read, counts) = tokio::join!(
                listing(&scope, Spot::Stream(scope.rev.clone())),
                tsumugi_vcs::worktree_line_counts(&scope.worktree, base),
            );
            let Listing::Diff(lines) = read? else {
                return Err("The repository did not return a line diff".into());
            };
            let counts = counts.map_err(|error| error.to_string())?;
            let generation = GENERATING
                .lock()
                .unwrap()
                .get(&(scope.worktree.clone(), scope.rev.clone()))
                .cloned();
            Ok(Answer::MobileReviewOverview {
                overview: Box::new(MobileReviewOverview {
                    files: summarize(&lines, &counts),
                    scope,
                    generation,
                    range,
                    worktree_base,
                }),
            })
        }
        MobileReviewRead::Resume => {
            crate::review_resume::read_resume(&crate::paths::instance_state(), &scope).await
        }
        MobileReviewRead::Since => {
            crate::review_resume::read_since(&crate::paths::instance_state(), &scope).await
        }
        MobileReviewRead::Comments => {
            crate::review_resume::comment_history(&crate::paths::instance_state(), &scope).await
        }
        MobileReviewRead::File {
            scope: expected,
            path,
        } => {
            if expected != scope {
                return Err("The session's change moved. Reload the review to continue".into());
            }
            let change = files(&scope)
                .await?
                .into_iter()
                .find(|c| c.path == path)
                .ok_or("This file is no longer in the change")?;
            let Listing::Diff(lines) =
                listing(&scope, Spot::Lines(scope.rev.clone(), change)).await?
            else {
                return Err("The repository did not return a line diff".into());
            };
            let words = tsumugi_core::diff_view::word_marks(&lines);
            Ok(Answer::MobileReviewPatch {
                patch: Box::new(MobileReviewPatch { lines, words }),
            })
        }
    }
}

fn summarize(lines: &[DiffLine], counts: &BTreeMap<String, (u32, u32)>) -> Vec<MobileReviewFile> {
    tsumugi_core::diff_view::parts(lines)
        .into_iter()
        .map(|(path, range)| {
            let (added, removed) = counts.get(&path).copied().unwrap_or_default();
            MobileReviewFile {
                path,
                added,
                removed,
                digest: review::digest(&lines[range]),
            }
        })
        .collect()
}

pub(crate) async fn start_guide(
    watched: &Watched,
    session: &str,
    scope: ReviewScope,
    range: ReviewRange,
) -> Result<Answer, String> {
    let worktree = check(&selected(watched, session)?, &scope, range).await?;
    let recipe = crate::settings::current()
        .ai_actions
        .resolve(AiAction::ReviewGuide, &worktree.repo)?;
    let key = (scope.worktree.clone(), scope.rev.clone());
    {
        let mut generations = GENERATING.lock().unwrap();
        if matches!(generations.get(&key), Some(MobileReviewGeneration::Running)) {
            return Ok(Answer::Done);
        }
        generations.insert(key.clone(), MobileReviewGeneration::Running);
    }
    crate::environment::spawn(async move {
        let answer = crate::generate::review_guide(
            scope.worktree,
            scope.rev,
            recipe.profile,
            recipe.args,
            recipe.template,
        )
        .await;
        let mut generations = GENERATING.lock().unwrap();
        match answer {
            Ok(_) => {
                generations.remove(&key);
            }
            Err(text) => {
                generations.insert(key, MobileReviewGeneration::Failed { text });
            }
        }
    });
    Ok(Answer::Done)
}

async fn open_comments(worktree: &Path) -> Result<Vec<review::Judged>, String> {
    let dir = crate::paths::instance_state();
    let path = worktree.to_owned();
    let comments = blocking(move || crate::review_comments::load(&dir, &path)).await?;
    Ok(crate::review_comments::judge(worktree, comments).await)
}

pub(crate) async fn send(
    watched: &Watched,
    id: &str,
    scope: ReviewScope,
    preview: &str,
    range: ReviewRange,
) -> Result<Answer, String> {
    let comments = open_comments(&scope.worktree).await?;
    let prompt = review::prompt(&comments);
    if prompt.is_empty() || prompt != preview {
        return Err("The review changed. Read the comments again before sending".into());
    }
    let session = selected(watched, id)?;
    check(&session, &scope, range).await?;
    if session.state.takes_every_key() {
        return Err("Answer the session before sending the review".into());
    }
    let answer = crate::asks::submit_prompt(id, session.agent, &prompt, &[], None, false).await?;
    if matches!(answer, Answer::Done) {
        let sent: Vec<_> = comments
            .into_iter()
            .map(|c| c.comment)
            .filter(review::Comment::is_carried)
            .collect();
        let dir = crate::paths::instance_state();
        if let Err(error) =
            blocking(move || crate::review_comments::mark_delivered(&dir, &scope.worktree, &sent))
                .await
        {
            return Ok(Answer::Unconfirmed {
                text: format!(
                    "The prompt was sent, but its comments could not be marked sent: {error}"
                ),
            });
        }
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "review_mobile_tests.rs"]
mod tests;
