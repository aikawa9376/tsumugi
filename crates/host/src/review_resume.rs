//! Resuming a guided review: reads the guide, the files and the diffs the
//! change has now, and judges them against what the host kept. Reading never
//! writes; only a move, a confirmation or a new comment does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tsumugi_model::repository::{Listing, Spot};
use tsumugi_model::review::{self, Change, Comment};
use tsumugi_model::review_resume::{CommentHistory, ReviewPosition, ReviewResume, ReviewSince};
use tsumugi_protocol::{Answer, ReviewScope};
use tsumugi_vcs::generate::ReviewFile;

use crate::asks::blocking;
use crate::{comment_context, review_comments, review_guides, review_progress, review_since};

async fn changed_paths(scope: &ReviewScope) -> Result<BTreeSet<String>, String> {
    let read = crate::details::load(Spot::Files(scope.rev.clone()), &scope.worktree).await;
    match read.listing? {
        Listing::Files(files) => Ok(files.into_iter().map(|file| file.path).collect()),
        _ => Err("The repository did not return changed files".into()),
    }
}

async fn guide(dir: &Path, scope: &ReviewScope) -> Result<Option<review::Guide>, String> {
    let (dir, worktree, rev) = (dir.to_owned(), scope.worktree.clone(), scope.rev.clone());
    blocking(move || review_guides::load(&dir, &worktree, &rev)).await
}

async fn progress(
    dir: &Path,
    scope: &ReviewScope,
) -> Result<tsumugi_model::review_resume::ReviewProgress, String> {
    let (dir, worktree, rev) = (dir.to_owned(), scope.worktree.clone(), scope.rev.clone());
    blocking(move || review_progress::load(&dir, &worktree, &rev)).await
}

pub(crate) async fn resume(dir: &Path, scope: &ReviewScope) -> Result<ReviewResume, String> {
    let (guide, progress, paths) = (
        guide(dir, scope).await?,
        progress(dir, scope).await?,
        changed_paths(scope).await?,
    );
    Ok(progress.resume(guide.as_ref(), &paths))
}

pub(crate) async fn read_resume(dir: &Path, scope: &ReviewScope) -> Result<Answer, String> {
    Ok(Answer::ReviewResume {
        resume: Box::new(resume(dir, scope).await?),
    })
}

/// Move the position when the move was based on what stands; either way the
/// answer is the position as it stands after.
pub(crate) async fn move_position(
    dir: &Path,
    scope: &ReviewScope,
    written_for: String,
    based_on: u64,
    position: ReviewPosition,
) -> Result<Answer, String> {
    let Some(guide) = guide(dir, scope).await? else {
        return Ok(Answer::ReviewPositionMoved {
            accepted: false,
            resume: Box::new(resume(dir, scope).await?),
        });
    };
    let (kept, worktree, rev) = (dir.to_owned(), scope.worktree.clone(), scope.rev.clone());
    let at = guide.clone();
    let (accepted, progress) = blocking(move || {
        review_progress::change(&kept, &worktree, &rev, |progress| {
            let accepted = progress.moved(&at, &written_for, based_on, position)?;
            Ok((accepted, accepted))
        })
    })
    .await?;
    let paths = changed_paths(scope).await?;
    Ok(Answer::ReviewPositionMoved {
        accepted,
        resume: Box::new(progress.resume(Some(&guide), &paths)),
    })
}

async fn files(scope: &ReviewScope) -> Result<Vec<ReviewFile>, String> {
    review_guides::diff(&scope.worktree, &scope.rev).await
}

async fn since_of(
    dir: &Path,
    scope: &ReviewScope,
    now: &[ReviewFile],
) -> Result<ReviewSince, String> {
    let (kept, worktree, rev) = (dir.to_owned(), scope.worktree.clone(), scope.rev.clone());
    let confirmed = blocking(move || review_since::load(&kept, &worktree, &rev)).await?;
    let guide = guide(dir, scope).await?;
    Ok(review_since::since(confirmed.as_ref(), now, guide.as_ref()))
}

pub(crate) async fn read_since(dir: &Path, scope: &ReviewScope) -> Result<Answer, String> {
    let now = files(scope).await?;
    Ok(Answer::ReviewSince {
        since: Box::new(since_of(dir, scope, &now).await?),
    })
}

/// Confirm the review point `token` names, if the change still reads so.
pub(crate) async fn confirm(
    dir: &Path,
    scope: &ReviewScope,
    token: &str,
    at_ms: u64,
    caps: review_since::Caps,
) -> Result<Answer, String> {
    let now = files(scope).await?;
    let confirmed = review_since::token(&now) == token;
    let now = if confirmed {
        let (kept, worktree, rev) = (dir.to_owned(), scope.worktree.clone(), scope.rev.clone());
        blocking(move || {
            review_since::confirm(&kept, &worktree, &rev, &now, at_ms, caps)?;
            Ok(now)
        })
        .await?
    } else {
        now
    };
    Ok(Answer::ReviewConfirmed {
        confirmed,
        since: Box::new(since_of(dir, scope, &now).await?),
    })
}

/// The comments the user made on this change, each with the lines around it
/// as they were and as they read now.
pub(crate) async fn comment_history(dir: &Path, scope: &ReviewScope) -> Result<Answer, String> {
    let (kept, worktree) = (dir.to_owned(), scope.worktree.clone());
    let (comments, contexts) = blocking(move || {
        Ok((
            review_comments::load(&kept, &worktree)?,
            comment_context::load(&kept, &worktree)?,
        ))
    })
    .await?;
    let mut diffs = review_comments::Diffs::new(&scope.worktree);
    let mut history = Vec::new();
    for comment in comments
        .into_iter()
        .filter(|comment| comment.rev == scope.rev && !comment.is_note() && !comment.is_github())
    {
        let lines = diffs.lines(&comment.rev, &comment.anchor.path).await;
        let context = contexts.get(&comment.id);
        history.push(CommentHistory {
            freshness: review::judge(&comment, lines),
            first_text: context.map_or_else(|| comment.text.clone(), |c| c.text.clone()),
            before: context.map(|c| c.before.clone()).unwrap_or_default(),
            now: tsumugi_model::review_resume::spot_now(&comment, lines),
            comment,
        });
    }
    Ok(Answer::ReviewCommentHistory { comments: history })
}

/// Make `change` to the comments of `worktree`. A new comment keeps the lines
/// around it as the diff reads now, if they read as the comment says; a
/// deleted one forgets them.
pub(crate) async fn change_review(
    dir: &Path,
    worktree: PathBuf,
    change: Change,
) -> Result<Vec<Comment>, String> {
    let (context, removed) = match &change {
        Change::Add(new) => {
            let mut diffs = review_comments::Diffs::new(&worktree);
            let lines = diffs.lines(&new.rev, &new.anchor.path).await;
            let made = Comment {
                id: 0,
                rev: new.rev.clone(),
                anchor: new.anchor.clone(),
                quoted: new.quoted.clone(),
                text: new.text.trim().to_owned(),
                resolved: false,
                sent: false,
                author: new.author.clone(),
                github: None,
            };
            (tsumugi_model::review_resume::context_of(&made, lines), None)
        }
        Change::Remove { id } => (None, Some(*id)),
        _ => (None, None),
    };
    let adding = matches!(change, Change::Add(_));
    let kept = dir.to_owned();
    blocking(move || {
        let comments = review_comments::change(&kept, &worktree, change)?;
        // The comment is made; what could not be kept beside it is only
        // history, so it does not undo the comment.
        let kept_beside = match (adding, context, removed) {
            (true, Some(context), _) => comments
                .last()
                .map(|made| comment_context::keep(&kept, &worktree, made.id, context)),
            (_, _, Some(id)) => Some(comment_context::forget(&kept, &worktree, id)),
            _ => None,
        };
        if let Some(Err(error)) = kept_beside {
            tracing::warn!(%error, "Cannot keep the lines around a review comment");
        }
        Ok(comments)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_guides::Replacement;
    use tsumugi_model::repository::Rev;
    use tsumugi_model::review::{
        Anchor, Guide, GuideDraft, GuideItem, GuideKind, GuideSection, NewComment, Side,
    };
    use tsumugi_model::review_resume::{
        GoneReason, GuideMention, ResumeState, SinceChange, SpotNow,
    };

    fn git(dir: &Path, args: &[&str]) {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .status()
                .unwrap()
                .success()
        );
    }

    /// A repository of a.txt, b.txt and c.txt, each of three lines.
    struct Repo {
        root: tempfile::TempDir,
        state: tempfile::TempDir,
    }

    impl Repo {
        fn new() -> Self {
            let repo = Self {
                root: tempfile::tempdir().unwrap(),
                state: tempfile::tempdir().unwrap(),
            };
            git(repo.root.path(), &["init", "-q"]);
            for name in ["a", "b", "c"] {
                repo.write(name, "one\ntwo\nthree\n");
            }
            git(repo.root.path(), &["add", "."]);
            git(repo.root.path(), &["commit", "-q", "-m", "first"]);
            repo
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.root.path().join(format!("{name}.txt")), text).unwrap();
        }

        fn scope(&self) -> ReviewScope {
            ReviewScope {
                worktree: self.root.path().to_owned(),
                rev: Rev::WorkingCopy,
            }
        }

        fn dir(&self) -> &Path {
            self.state.path()
        }

        fn state_files(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(self.dir())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn keep_guide(&self, titles: &[(&str, &[&str])]) -> Guide {
            let guide = Guide {
                rev: Rev::WorkingCopy,
                draft: GuideDraft {
                    summary: "One.\nTwo.".into(),
                    sections: titles
                        .iter()
                        .map(|(title, paths)| GuideSection {
                            title: (*title).into(),
                            kind: GuideKind::Core,
                            explanation: "Why.".into(),
                            items: paths
                                .iter()
                                .map(|path| GuideItem {
                                    path: (*path).into(),
                                    hunks: None,
                                })
                                .collect(),
                        })
                        .collect(),
                },
                digests: Default::default(),
            };
            review_guides::keep(
                self.dir(),
                &self.scope().worktree,
                guide.clone(),
                Replacement::Any,
            )
            .unwrap();
            guide
        }
    }

    fn at(section: u32, title: &str, path: &str) -> ReviewPosition {
        ReviewPosition {
            section,
            title: title.into(),
            item: Some(0),
            path: Some(path.into()),
        }
    }

    async fn moved(
        repo: &Repo,
        guide: &Guide,
        based_on: u64,
        to: ReviewPosition,
    ) -> (bool, ReviewResume) {
        let answer = move_position(repo.dir(), &repo.scope(), guide.version(), based_on, to)
            .await
            .unwrap();
        let Answer::ReviewPositionMoved { accepted, resume } = answer else {
            panic!("a move answers with the position");
        };
        (accepted, *resume)
    }

    #[tokio::test]
    async fn opening_and_reading_the_review_write_nothing() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        resume(repo.dir(), &repo.scope()).await.unwrap();
        read_since(repo.dir(), &repo.scope()).await.unwrap();
        comment_history(repo.dir(), &repo.scope()).await.unwrap();
        repo.keep_guide(&[("Core", &["a.txt"])]);
        let before = repo.state_files();
        let read = resume(repo.dir(), &repo.scope()).await.unwrap();
        assert_eq!((read.revision, read.state), (0, ResumeState::Unread));
        read_since(repo.dir(), &repo.scope()).await.unwrap();
        comment_history(repo.dir(), &repo.scope()).await.unwrap();
        assert_eq!(repo.state_files(), before);
        assert!(
            !before
                .iter()
                .any(|name| name.contains("progress") || name.contains("confirmed"))
        );
    }

    #[tokio::test]
    async fn a_stale_screens_move_is_refused_and_answers_the_position_that_stands() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        repo.write("b", "one\nTWO\nthree\n");
        let guide = repo.keep_guide(&[("Core", &["a.txt"]), ("Tests", &["b.txt"])]);
        let (phone, desktop) = (at(0, "Core", "a.txt"), at(1, "Tests", "b.txt"));
        assert!(moved(&repo, &guide, 0, phone.clone()).await.0);
        // The desktop saw revision 1 and goes on to the next section.
        assert!(moved(&repo, &guide, 1, desktop.clone()).await.0);
        // The phone, still on revision 1, wants to move back: refused.
        let (accepted, current) = moved(&repo, &guide, 1, phone).await;
        assert!(!accepted);
        assert_eq!(current.revision, 2);
        assert_eq!(current.state, ResumeState::Continue { position: desktop });
        // A move to what the guide does not have is an error, not a write.
        assert!(
            move_position(
                repo.dir(),
                &repo.scope(),
                guide.version(),
                2,
                at(5, "Nope", "a.txt")
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn a_regenerated_guide_with_the_same_titles_makes_the_position_gone() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        repo.write("b", "one\nTWO\nthree\n");
        let old = repo.keep_guide(&[("Core", &["a.txt"]), ("Tests", &["b.txt"])]);
        moved(&repo, &old, 0, at(1, "Tests", "b.txt")).await;
        let new = repo.keep_guide(&[("Core", &["a.txt", "b.txt"]), ("Tests", &["b.txt"])]);
        let read = resume(repo.dir(), &repo.scope()).await.unwrap();
        assert_eq!(read.guide, Some(new.version()));
        let ResumeState::Gone {
            reason,
            re_review,
            missing,
            ..
        } = read.state
        else {
            panic!("the position belonged to the old guide");
        };
        assert_eq!(reason, GoneReason::GuideReplaced);
        assert_eq!(re_review.len(), 1);
        assert_eq!(re_review[0].paths, ["b.txt"]);
        assert!(missing.is_empty());
        // The old guide's write is refused; one made in the new guide stands.
        let (accepted, _) = moved(&repo, &old, 1, at(0, "Core", "a.txt")).await;
        assert!(!accepted);
        let (accepted, now) = moved(&repo, &new, 1, at(0, "Core", "a.txt")).await;
        assert!(accepted);
        assert!(matches!(now.state, ResumeState::Continue { .. }));
    }

    #[tokio::test]
    async fn a_file_that_left_the_change_makes_the_position_gone_and_is_named() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        let guide = repo.keep_guide(&[("Core", &["a.txt"])]);
        moved(&repo, &guide, 0, at(0, "Core", "a.txt")).await;
        git(repo.root.path(), &["checkout", "--", "a.txt"]);
        let read = resume(repo.dir(), &repo.scope()).await.unwrap();
        let ResumeState::Gone {
            reason, missing, ..
        } = read.state
        else {
            panic!("the file is no longer changed");
        };
        assert_eq!(
            (reason, missing),
            (GoneReason::FileRemoved, vec!["a.txt".to_owned()])
        );
        // Deleting the guide is a reason of its own.
        repo.write("a", "one\nTWO\nthree\n");
        review_guides::delete(repo.dir(), &repo.scope().worktree, &Rev::WorkingCopy).unwrap();
        let ResumeState::Gone { reason, .. } =
            resume(repo.dir(), &repo.scope()).await.unwrap().state
        else {
            panic!("the guide is gone");
        };
        assert_eq!(reason, GoneReason::GuideDeleted);
    }

    #[tokio::test]
    async fn positions_of_other_worktrees_and_changes_do_not_mix() {
        let (one, two) = (Repo::new(), Repo::new());
        for repo in [&one, &two] {
            repo.write("a", "one\nTWO\nthree\n");
        }
        let guide = one.keep_guide(&[("Core", &["a.txt"])]);
        two.keep_guide(&[("Core", &["a.txt"])]);
        moved(&one, &guide, 0, at(0, "Core", "a.txt")).await;
        assert_eq!(
            resume(two.dir(), &two.scope()).await.unwrap().state,
            ResumeState::Unread
        );
        let other_change = ReviewScope {
            rev: Rev::Branch("HEAD".into()),
            ..one.scope()
        };
        assert_eq!(
            resume(one.dir(), &other_change).await.unwrap().state,
            ResumeState::Unread
        );
    }

    async fn since(repo: &Repo) -> ReviewSince {
        match read_since(repo.dir(), &repo.scope()).await.unwrap() {
            Answer::ReviewSince { since } => *since,
            other => panic!("{other:?}"),
        }
    }

    async fn confirm_now(
        repo: &Repo,
        token: &str,
        caps: review_since::Caps,
    ) -> (bool, ReviewSince) {
        match confirm(repo.dir(), &repo.scope(), token, 99, caps)
            .await
            .unwrap()
        {
            Answer::ReviewConfirmed { confirmed, since } => (confirmed, *since),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn changes_since_the_confirmed_point_include_files_the_guide_leaves_out() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        repo.write("b", "one\nTWO\nthree\n");
        repo.keep_guide(&[("Core", &["a.txt", "b.txt"])]);
        // Nothing was confirmed: nothing to compare with, and opening is not it.
        let first = since(&repo).await;
        assert_eq!((first.confirmed_at_ms, first.files.len()), (None, 0));
        let (confirmed, now) = confirm_now(&repo, &first.token, review_since::CAPS).await;
        assert!(confirmed);
        assert_eq!(now.confirmed_at_ms, Some(99));
        assert!(now.files.is_empty());
        assert_eq!(now.unchanged, 2);
        // The agent works on: a is put back, b changes again, c is new work.
        git(repo.root.path(), &["checkout", "--", "a.txt"]);
        repo.write("b", "one\nTWO\nthree\nfour\n");
        repo.write("c", "ONE\ntwo\nthree\n");
        let now = since(&repo).await;
        let seen: Vec<_> = now
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change, f.mention))
            .collect();
        assert_eq!(
            seen,
            [
                ("a.txt", SinceChange::Removed, GuideMention::InGuide),
                ("b.txt", SinceChange::Changed, GuideMention::InGuide),
                ("c.txt", SinceChange::Added, GuideMention::NotInGuide),
            ]
        );
        assert!(now.files[1].lines.iter().any(|l| l.text == "++four"));
        assert!(!now.files[1].lines.iter().any(|l| l.text.starts_with("-+")));
    }

    #[tokio::test]
    async fn confirming_something_other_than_what_was_shown_is_refused() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        let shown = since(&repo).await;
        repo.write("a", "one\nTWO\nthree\nfour\n");
        let (confirmed, now) = confirm_now(&repo, &shown.token, review_since::CAPS).await;
        assert!(!confirmed);
        assert_ne!(now.token, shown.token);
        assert_eq!(now.confirmed_at_ms, None);
        assert!(
            !repo
                .state_files()
                .iter()
                .any(|name| name.contains("confirmed"))
        );
    }

    #[tokio::test]
    async fn lines_over_the_cap_say_history_expired_instead_of_vanishing() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        let shown = since(&repo).await;
        let tiny = review_since::Caps {
            change: 3,
            total: 3,
        };
        assert!(confirm_now(&repo, &shown.token, tiny).await.0);
        repo.write("a", "one\nTWO\nthree\nfour\n");
        let now = since(&repo).await;
        assert_eq!(now.files.len(), 1);
        let file = &now.files[0];
        assert_eq!(file.change, SinceChange::Changed);
        assert!(file.history_expired);
        assert!(!file.lines.is_empty());
    }

    fn comment(path: &str, line: u32, quoted: &str) -> Change {
        Change::Add(NewComment {
            rev: Rev::WorkingCopy,
            anchor: Anchor {
                path: path.into(),
                side: Side::New,
                start: line,
                end: line,
            },
            quoted: vec![quoted.into()],
            text: "why this".into(),
            author: None,
        })
    }

    async fn history(repo: &Repo) -> Vec<CommentHistory> {
        match comment_history(repo.dir(), &repo.scope()).await.unwrap() {
            Answer::ReviewCommentHistory { comments } => comments,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_comment_keeps_its_first_text_and_lines_and_is_never_rebound() {
        use tsumugi_model::review::Freshness;
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        let worktree = repo.scope().worktree;
        let made = change_review(repo.dir(), worktree.clone(), comment("a.txt", 2, "TWO"))
            .await
            .unwrap();
        let id = made[0].id;
        let [now] = &history(&repo).await[..] else {
            panic!("one comment was made");
        };
        assert_eq!(now.freshness, Freshness::Current);
        assert_eq!(now.first_text, "why this");
        assert!(now.before.iter().any(|l| l.text == "+TWO"));
        assert!(matches!(now.now, SpotNow::Same { .. }));
        // Edited later, the first text stays; the lines go: still outdated.
        let edit = Change::Edit {
            id,
            text: "edited".into(),
        };
        change_review(repo.dir(), worktree.clone(), edit)
            .await
            .unwrap();
        repo.write("a", "one\n2\nthree\n");
        let [now] = &history(&repo).await[..] else {
            panic!("the comment stays");
        };
        assert_eq!(now.comment.text, "edited");
        assert_eq!(now.first_text, "why this");
        assert!(now.before.iter().any(|l| l.text == "+TWO"));
        assert_eq!(now.freshness, Freshness::Outdated);
        assert!(matches!(now.now, SpotNow::Edited { .. }));
        // The lines read elsewhere: found, but the comment is not moved.
        repo.write("a", "zero\none\nTWO\nthree\n");
        let [now] = &history(&repo).await[..] else {
            panic!("the comment stays");
        };
        assert!(matches!(now.now, SpotNow::Moved { .. }));
        assert_eq!(now.freshness, Freshness::Outdated);
        assert_eq!((now.comment.anchor.start, now.comment.anchor.end), (2, 2));
        // The lines are gone altogether, and so is the file's change.
        git(repo.root.path(), &["checkout", "--", "a.txt"]);
        let [now] = &history(&repo).await[..] else {
            panic!("the comment stays");
        };
        assert_eq!(now.now, SpotNow::Gone);
        assert_eq!(now.freshness, Freshness::Outdated);
        assert!(!now.comment.resolved);
        assert_eq!(now.comment.anchor.start, 2);
        // Deleting the comment forgets its lines.
        change_review(repo.dir(), worktree.clone(), Change::Remove { id })
            .await
            .unwrap();
        assert!(history(&repo).await.is_empty());
        assert!(
            comment_context::load(repo.dir(), &worktree)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_comment_made_before_lines_were_kept_shows_no_earlier_lines() {
        let repo = Repo::new();
        repo.write("a", "one\nTWO\nthree\n");
        let worktree = repo.scope().worktree;
        review_comments::change(repo.dir(), &worktree, comment("a.txt", 2, "TWO")).unwrap();
        let [now] = &history(&repo).await[..] else {
            panic!("one comment was made");
        };
        assert!(now.before.is_empty());
        assert_eq!(now.first_text, "why this");
    }
}
