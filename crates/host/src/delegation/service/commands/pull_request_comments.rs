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
            "body": &comment.body,
            "url": &comment.url,
        })
    };
    let threads = read.threads.iter().map(|thread| json!({
        "id": &thread.id,
        "path": &thread.path,
        "side": thread.side.map(|side| match side { Side::Old => "old", Side::New => "new" }),
        "start_line": thread.start_line,
        "end_line": thread.end_line,
        "quote": &thread.quote,
        "resolved": thread.resolved,
        "outdated": thread.outdated,
        "comments": thread.comments.iter().map(remark).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let reviews = read
        .reviews
        .iter()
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
    let head = read.head;
    json!({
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
        "comments": read.comments.iter().map(remark).collect::<Vec<_>>(),
    })
}
