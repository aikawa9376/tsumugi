use super::*;

#[test]
fn only_a_github_pull_request_address_is_accepted() {
    let key =
        pull_key_from_url("https://github.com/Owner/Repo/pull/42#pullrequestreview-9").unwrap();
    assert_eq!(key.repository, "owner/repo");
    assert_eq!(key.number, 42);
    for url in [
        "https://example.com/o/r/pull/7",
        "https://github.com/o/r/issues/7",
        "https://github.com/o/r/pull/0",
        "https://github.com/o/r/pull/7/files",
        "https://github.com/o/r/pull/7?foo",
        "https://github.com/o/r/pull/+7",
        "https://github.com@elsewhere/o/r/pull/7",
    ] {
        assert!(pull_key_from_url(url).is_err(), "{url}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_graphql_failure_cannot_look_like_a_complete_page() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    std::fs::write(
        &gh,
        r#"#!/bin/sh
[ "$1 $2 $3 $4" = "api graphql --hostname github.com" ] || exit 9
printf '%s\n' '{"data":{"node":{"page":{"nodes":[],"pageInfo":{"hasNextPage":false,"endCursor":null}}}},"errors":[{"message":"rate limit exceeded"}]}'
"#,
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = Graph(gh.to_str().unwrap())
        .next::<Feedback>("PR_42", "a", "PullRequest", "comments", "id")
        .await
        .unwrap_err();
    assert!(error.contains("rate limit exceeded"), "{error}");
}

#[cfg(unix)]
#[tokio::test]
async fn every_feedback_connection_and_thread_reply_is_paginated_on_a_closed_pull() {
    use serde_json::{Value, json};
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    std::fs::write(
        &gh,
        r#"#!/bin/sh
[ "$1 $2 $3 $4 $5" = "api graphql --hostname github.com -f" ] || exit 9
case "$6" in query=query*) ;; *) exit 9 ;; esac
for arg do
    case "$arg" in
        cursor=*) exec cat "$(dirname "$0")/${arg#cursor=}.json" ;;
    esac
done
exec cat "$(dirname "$0")/first.json"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let page = |nodes, cursor: Option<&str>| {
        json!({
            "nodes": nodes, "pageInfo": {"hasNextPage": cursor.is_some(), "endCursor": cursor}
        })
    };
    let remark = |id, state: Option<&str>| {
        json!({
            "id": id, "author": {"id": "user", "login": "anne"}, "body": "",
            "url": "https://github.com/o/r/pull/42", "state": state,
            "diffHunk": "@@ -1,1 +1,1 @@\n-old\n+new"
        })
    };
    let thread = |id, comments: Value| {
        json!({
            "id": id, "path": "src/source.rs", "diffSide": "LEFT", "originalLine": 1,
            "isResolved": true, "isOutdated": true, "comments": comments
        })
    };
    let save = |name, data: Value| {
        std::fs::write(dir.path().join(format!("{name}.json")), data.to_string()).unwrap();
    };
    save(
        "first",
        json!({"data": {
            "viewer": {"id": "viewer-id", "login": "viewer"},
            "repository": {"pullRequest": {
                "id": "pr", "number": 42, "title": "Change", "url": "https://github.com/o/r/pull/42",
                "state": "CLOSED", "isDraft": false, "reviewRequests": {"totalCount": 0},
                "headRepository": {"nameWithOwner": "fork/r"}, "headRefName": "feature",
                "baseRefName": "main", "headRefOid": "commit",
                "commits":{"nodes":[{"commit":{"oid":"commit","statusCheckRollup":{"id":"rollup",
                    "contexts":page(json!([{},{"id":"pass","name":"lint","conclusion":"SUCCESS"}]),Some("checks"))
                }}}]},
                "reviewThreads": page(json!([thread("t1", page(json!([remark("i1", None)]), Some("inline")))]), Some("threads")),
                "reviews": page(json!([remark("r1", Some("PENDING"))]), Some("reviews")),
                "comments": page(json!([remark("c1", None)]), Some("comments"))
            }}
        }}),
    );
    for (name, nodes) in [
        (
            "checks",
            json!([{"id":"run","name":"build","conclusion":"FAILURE","summary":"compile error","detailsUrl":"https://example.org/build"}]),
        ),
        ("inline", json!([remark("i2", None)])),
        ("threads", json!([thread("t2", page(json!([]), None))])),
        ("reviews", json!([remark("r2", Some("APPROVED"))])),
        ("comments", json!([remark("c2", None)])),
    ] {
        save(name, json!({"data":{"node":{"page":page(nodes, None)}}}));
    }

    let key = pull_key_from_url("https://github.com/o/r/pull/42").unwrap();
    let graph = Graph(gh.to_str().unwrap());
    let read = graph.read(&key, true).await.unwrap();
    assert_eq!(read.failures.len(), 1);
    assert_eq!(read.failures[0].name, "build");
    assert_eq!(read.failures[0].url, "https://example.org/build");
    assert_eq!(read.head.state, PullState::Closed);
    assert_eq!(read.head.head_repository.as_deref(), Some("fork/r"));
    assert_eq!(read.threads.len(), 2);
    assert_eq!(read.threads[0].quote.as_deref(), Some("old"));
    assert!(read.threads[0].resolved && read.threads[0].outdated);
    assert_eq!(read.threads[0].comments[1].id, "i2");
    assert_eq!(
        read.reviews
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["r2"]
    );
    assert_eq!(read.comments[1].id, "c2");

    std::fs::remove_file(dir.path().join("comments.json")).unwrap();
    assert!(graph.read(&key, true).await.is_err());
    let closed = graph.read(&key, false).await.unwrap();
    assert!(closed.comments.is_empty());
}
