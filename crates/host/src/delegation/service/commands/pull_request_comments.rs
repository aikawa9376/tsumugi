//! Read-only pull request feedback for agents on the work host.

use serde_json::{Value, json};
use std::path::Path;
use tsumugi_vcs::{github, inspect};

use super::{Context, directory};
use crate::delegation::{Code, Error, Result, Session, protocol};

fn refused(text: impl Into<String>) -> Error {
    Error::new(Code::Refused, text)
}

pub(in crate::delegation::service) async fn read(
    context: &Context,
    caller: &Session,
    asked: protocol::PullRequestComments,
) -> Result<Value> {
    use crate::pull_request_comments::destination;

    let (key, named) = match asked {
        protocol::PullRequestComments::Url { url } => {
            (github::pull_key_from_url(&url).map_err(refused)?, None)
        }
        protocol::PullRequestComments::Checkout { dir, number } => {
            if dir.as_os_str().is_empty() {
                return Err(refused("Choose a directory of a Git checkout"));
            }
            let dir = directory(caller, Some(dir))?;
            let tree = inspect(&dir)
                .await
                .ok_or_else(|| refused("Choose a directory of a Git checkout"))?;
            let remote = github::remote(&tree.path)
                .await
                .ok_or_else(|| refused("The checkout has no GitHub remote"))?;
            (
                github::checked_pull_key(&remote.slug, number).map_err(refused)?,
                Some(tree),
            )
        }
    };
    let read = context
        .watched
        .pull_request_comments()
        .github_feedback(&key, true)
        .await
        .map_err(refused)?;
    let known = {
        let host = context.watched.host();
        destination::trees(host.work().tree().tree())
    };
    let mut known = known;
    if let Some(tree) = named
        && !known.iter().any(|seen| seen.path == tree.path)
    {
        known.push(tree);
    }
    let checkouts = destination::checkouts(known).await;
    let preferred = context
        .call(move |store| store.pull_request_checkouts(&key))
        .await?;
    let worktree = destination::choose(&read.head, &checkouts, &preferred)
        .ok()
        .map(|checkout| &checkout.tree.path);
    let worktree = match worktree {
        Some(path) if destination::verify(path, &read.head, &preferred).await => {
            Some(path.as_path())
        }
        _ => None,
    };
    Ok(feedback_json(read, worktree))
}

fn feedback_json(read: github::PullComments, worktree: Option<&Path>) -> Value {
    use tsumugi_model::review::Side;

    let remark = |comment: &github::Feedback| {
        json!({
            "id": &comment.id,
            "author": comment.author.as_ref().map(|author| &author.login),
            "body": shortened(&comment.body),
            "url": &comment.url,
        })
    };
    let threads = read
        .threads
        .iter()
        .map(|thread| {
            // The first says what it is about, the last how it stands.
            let later = thread.comments.len().saturating_sub(THREAD_COMMENTS - 1).max(1);
            let comments = thread
                .comments
                .iter()
                .enumerate()
                .filter(|(i, _)| *i == 0 || *i >= later)
                .map(|(_, comment)| remark(comment))
                .collect::<Vec<_>>();
            let left_out = thread.comments.len() - comments.len();
            let mut value = json!({
                "id": &thread.id,
                "path": &thread.path,
                "side": thread.side.map(|side| match side { Side::Old => "old", Side::New => "new" }),
                "start_line": thread.start_line,
                "end_line": thread.end_line,
                "quote": thread.quote.as_deref().map(shortened),
                "resolved": thread.resolved,
                "outdated": thread.outdated,
                "comments": comments,
            });
            if left_out > 0 {
                value["omitted_comments"] = json!(left_out);
            }
            value
        })
        .collect::<Vec<_>>();
    let reviews = read
        .reviews
        .iter()
        // GitHub makes one of these for each batch of line comments, which
        // the threads hold already.
        .filter(|review| {
            !review.body.trim().is_empty()
                || !review
                    .state
                    .as_ref()
                    .is_some_and(|state| state.eq_ignore_ascii_case("commented"))
        })
        .map(|review| {
            let mut value = remark(review);
            value["review_state"] = json!(
                review
                    .state
                    .as_ref()
                    .map(|state| state.to_ascii_lowercase())
            );
            value
        })
        .collect::<Vec<_>>();
    let comments = read.comments.iter().map(remark).collect::<Vec<_>>();
    let ([threads, reviews, comments], omitted) = fitted([threads, reviews, comments], ANSWER);
    let head = read.head;
    let mut answer = json!({
        "repository": head.pull.key.repository,
        "number": head.pull.key.number,
        "url": head.pull.url,
        "title": head.pull.title,
        "stage": head.pull.stage,
        "state": head.state,
        "head_repository": head.head_repository,
        "head_branch": head.head_branch,
        "base_branch": head.base_branch,
        "head_commit": head.head_commit,
        "worktree": worktree,
        "threads": threads,
        "reviews": reviews,
        "comments": comments,
    });
    if omitted != [0; 3] {
        answer["omitted"] = json!({
            "threads": omitted[0],
            "reviews": omitted[1],
            "comments": omitted[2],
            "note": "Left out for length: resolved threads first, then the oldest comments and reviews. Read them at the pull request's url, or call again once threads are resolved.",
        });
    }
    answer
}

/// The most bytes of feedback in one answer: it goes into an agent's context.
const ANSWER: usize = 60_000;
/// The most characters kept of one comment or quote.
const BODY: usize = 3_000;
const THREAD_COMMENTS: usize = 10;

fn shortened(text: &str) -> String {
    match text.char_indices().nth(BODY) {
        Some((end, _)) => format!("{} … (cut, the rest is at its url)", &text[..end]),
        None => text.into(),
    }
}

/// `[threads, reviews, comments]`, each in its order, with what does not fit
/// in `room` left out and counted. Unresolved threads go in first, then the
/// newest reviews and comments, then resolved threads.
fn fitted(all: [Vec<Value>; 3], mut room: usize) -> ([Vec<Value>; 3], [usize; 3]) {
    let mut order: Vec<_> = all
        .iter()
        .enumerate()
        .flat_map(|(list, values)| (0..values.len()).map(move |i| (list, i)))
        .collect();
    order.sort_by_key(|&(list, i)| match list {
        0 if all[0][i]["resolved"] == true => (3, i),
        0 => (0, i),
        _ => (list, all[list].len() - i),
    });
    let mut kept = std::collections::BTreeSet::new();
    for (list, i) in order {
        let size = all[list][i].to_string().len();
        if size > room {
            break;
        }
        room -= size;
        kept.insert((list, i));
    }
    let mut omitted = [0; 3];
    let mut list = 0;
    let fitted = all.map(|values| {
        let whole = values.len();
        let values: Vec<_> = values
            .into_iter()
            .enumerate()
            .filter(|(i, _)| kept.contains(&(list, *i)))
            .map(|(_, value)| value)
            .collect();
        omitted[list] = whole - values.len();
        list += 1;
        values
    });
    (fitted, omitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_keeps_open_threads_and_the_newest_words_and_counts_the_rest() {
        let thread = |id: u32, resolved: bool| json!({"id": id, "resolved": resolved});
        let said = |id: u32| json!({"id": id, "body": "1234567890"});
        let all = || {
            [
                vec![thread(1, true), thread(2, false), thread(3, false)],
                vec![said(1), said(2)],
                vec![said(1), said(2), said(3)],
            ]
        };
        assert_eq!(fitted(all(), 10_000), (all(), [0, 0, 0]));
        let size = |value: Value| value.to_string().len();
        let room = 2 * size(thread(2, false)) + 4 * size(said(1));
        let (kept, omitted) = fitted(all(), room);
        assert_eq!(kept[0], [thread(2, false), thread(3, false)]);
        assert_eq!(kept[1], [said(1), said(2)]);
        assert_eq!(kept[2], [said(2), said(3)]);
        assert_eq!(omitted, [1, 0, 1]);
    }

    #[test]
    fn a_long_body_is_cut_between_characters() {
        assert_eq!(shortened("short"), "short");
        let cut = shortened(&"あ".repeat(BODY + 1));
        assert!(cut.starts_with(&"あ".repeat(BODY)) && cut.contains("cut"));
    }
}
