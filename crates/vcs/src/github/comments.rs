//! Complete reads of GitHub pull request feedback.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tsumugi_model::PullState;
use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
use tsumugi_model::review::Side;

use super::{Remote, lines, reason, remotes, review_of, slug_of};
use crate::{Error, READ_LIMIT, run_output_with_limit, run_read};

const PULL: &str = "number title url state isDraft reviewDecision reviewRequests(first:1){totalCount} headRepository{nameWithOwner} headRefName baseRefName headRefOid";
const REMARK: &str = "id authorAssociation author{__typename login ... on Node{id}} body url";
const PAGE: &str = "pageInfo{hasNextPage endCursor}";
const INLINE_FIELDS: &str = "diffHunk pullRequestReview{state}";

#[derive(Debug, Clone, Deserialize)]
pub struct Account {
    pub login: String,
    pub id: Option<String>,
    /// What kind of account GitHub says it is: `User`, `Bot`.
    #[serde(default, rename = "__typename")]
    pub kind: Option<String>,
}

impl Account {
    pub fn same_as(&self, other: &Self) -> bool {
        match (&self.id, &other.id) {
            (Some(a), Some(b)) => a == b,
            _ => self.login.eq_ignore_ascii_case(&other.login),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCommentHead {
    pub pull: LinkedPull,
    pub state: PullState,
    pub head_repository: Option<String>,
    pub head_branch: String,
    pub base_branch: String,
    pub head_commit: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feedback {
    pub id: String,
    pub author: Option<Account>,
    /// What the author is to the repository: `MEMBER`, `NONE`.
    #[serde(default)]
    pub author_association: Option<String>,
    pub body: String,
    pub url: String,
    pub state: Option<String>,
    diff_hunk: Option<String>,
    pull_request_review: Option<ReviewStatus>,
}

impl Feedback {
    /// Whether it was written by someone the repository lets write, or by an
    /// app installed there, rather than by anyone who can read it.
    pub fn from_a_writer(&self) -> bool {
        matches!(
            self.author_association.as_deref(),
            Some("OWNER" | "MEMBER" | "COLLABORATOR")
        ) || self
            .author
            .as_ref()
            .is_some_and(|author| author.kind.as_deref() == Some("Bot"))
    }
}

#[derive(Debug, Deserialize)]
struct ReviewStatus {
    state: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadPage {
    id: String,
    #[serde(flatten)]
    location: lines::ThreadLocation,
    comments: Page<Feedback>,
}

pub struct FeedbackThread {
    pub id: String,
    pub path: String,
    pub side: Option<Side>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub quote: Option<String>,
    pub resolved: bool,
    pub outdated: bool,
    pub comments: Vec<Feedback>,
}

pub struct FailedCheck {
    pub id: String,
    pub name: String,
    pub url: String,
    pub summary: String,
}

pub struct PullComments {
    pub failures: Vec<FailedCheck>,
    pub head: PullCommentHead,
    pub viewer: Option<Account>,
    pub threads: Vec<FeedbackThread>,
    pub reviews: Vec<Feedback>,
    pub comments: Vec<Feedback>,
}

/// Accept the GitHub pull request itself as a target.
pub fn pull_key_from_url(url: &str) -> Result<PullKey, String> {
    let invalid = || "Expected a https://github.com/owner/repo/pull/number URL".to_string();
    let (url, _) = url.split_once('#').unwrap_or((url, ""));
    let path = url
        .strip_prefix("https://github.com/")
        .ok_or_else(invalid)?;
    let (repository, number) = path.rsplit_once("/pull/").ok_or_else(invalid)?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let number = number.parse::<u64>().map_err(|_| invalid())?;
    checked_pull_key(repository, number)
}

pub fn checked_pull_key(repository: &str, number: u64) -> Result<PullKey, String> {
    let (owner, repo) = repository
        .split_once('/')
        .ok_or("Expected a GitHub repository as owner/name")?;
    let component = |s: &str| {
        !s.is_empty()
            && !matches!(s, "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    if !component(owner) || !component(repo) || number == 0 || number > i32::MAX as u64 {
        return Err(
            "Expected a GitHub pull request with a valid repository and positive number".into(),
        );
    }
    Ok(PullKey {
        repository: repository.to_ascii_lowercase(),
        number,
    })
}

/// Every GitHub fetch remote is a possible base repository for discovery.
/// A destination is matched by the branch's own remote separately.
pub async fn github_remotes(root: &Path) -> Vec<Remote> {
    let Ok(out) = run_read("git", &["remote", "-v"], Some(root)).await else {
        return Vec::new();
    };
    remotes(&out)
        .into_iter()
        .filter_map(|(name, url)| {
            Some(Remote {
                name,
                slug: slug_of(&url)?,
            })
        })
        .collect()
}

/// The GitHub repository this checked out branch tracks or pushes to.
pub async fn branch_repository(root: &Path, branch: &str, remotes: &[Remote]) -> Option<String> {
    let tracked = format!("refs/heads/{branch}");
    let fields = "%(push:remotename)%00%(upstream:remotename)";
    let format = format!("--format={fields}");
    let out = run_read("git", &["for-each-ref", &format, &tracked], Some(root))
        .await
        .ok()?;
    let (push, upstream) = out.trim_end().split_once('\0').unwrap_or_default();
    if !push.is_empty() {
        let url = run_read("git", &["remote", "get-url", "--push", push], Some(root))
            .await
            .ok()?;
        return slug_of(url.trim());
    }
    if !upstream.is_empty() {
        return remotes
            .iter()
            .find(|remote| remote.name == upstream)
            .map(|remote| remote.slug.clone());
    }
    // With more than one possible head repository a branch without tracking
    // cannot identify a fork by its name alone.
    let [remote] = remotes else { return None };
    let push_url = run_read(
        "git",
        &["remote", "get-url", "--push", &remote.name],
        Some(root),
    )
    .await
    .ok()?;
    slug_of(push_url.trim())
}

pub async fn read_pull_comments(
    key: &PullKey,
    include_closed: bool,
) -> Result<PullComments, String> {
    Graph("gh").read(key, include_closed).await
}

/// Open pull requests of a repository, including drafts.
pub async fn open_comment_pulls(repository: &str) -> Result<Vec<PullCommentHead>, String> {
    Graph("gh").open(repository).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullData<T> {
    pull_request: T,
}

#[derive(Deserialize)]
struct GraphRead<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<GraphError>,
}

#[derive(Deserialize)]
struct GraphError {
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    nodes: Vec<T>,
    page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

impl PageInfo {
    fn next(&self, seen: &mut HashSet<String>) -> Result<Option<String>, String> {
        if !self.has_next_page {
            return Ok(None);
        }
        self.end_cursor
            .as_ref()
            .filter(|cursor| !cursor.is_empty() && seen.insert((*cursor).clone()))
            .cloned()
            .map(Some)
            .ok_or_else(|| "GitHub did not return a new cursor for the remaining feedback".into())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadFields {
    number: u64,
    title: String,
    url: String,
    #[serde(deserialize_with = "pull_state")]
    state: PullState,
    is_draft: bool,
    review_decision: Option<String>,
    review_requests: Count,
    head_repository: Option<NamedRepository>,
    head_ref_name: String,
    base_ref_name: String,
    head_ref_oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NamedRepository {
    name_with_owner: String,
}

fn pull_state<'de, D: serde::Deserializer<'de>>(d: D) -> Result<PullState, D::Error> {
    let state = String::deserialize(d)?;
    match state.as_str() {
        "OPEN" => Ok(PullState::Open),
        "CLOSED" => Ok(PullState::Closed),
        "MERGED" => Ok(PullState::Merged),
        _ => Err(serde::de::Error::custom(format!(
            "unknown pull request state: {state}"
        ))),
    }
}

impl HeadFields {
    fn into_head(self, repository: &str) -> Result<PullCommentHead, String> {
        let key = checked_pull_key(repository, self.number)?;
        if pull_key_from_url(&self.url)? != key {
            return Err("GitHub returned a different pull request".into());
        }
        Ok(PullCommentHead {
            pull: LinkedPull {
                key,
                url: self.url,
                title: self.title,
                stage: Some(PullStage::of(
                    self.state,
                    self.is_draft,
                    review_of(self.review_decision.as_deref()),
                    self.review_requests.total_count > 0,
                )),
                stale: false,
            },
            state: self.state,
            head_repository: self.head_repository.map(|repo| repo.name_with_owner),
            head_branch: self.head_ref_name,
            base_branch: self.base_ref_name,
            head_commit: self.head_ref_oid,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullFields {
    id: String,
    #[serde(flatten)]
    head: HeadFields,
    commits: Option<Commits>,
    review_threads: Page<ThreadPage>,
    reviews: Page<Feedback>,
    comments: Page<Feedback>,
}

#[derive(Deserialize)]
struct FeedbackData {
    viewer: Option<Account>,
    repository: PullData<PullFields>,
}

#[derive(Deserialize)]
struct NodePage<T> {
    node: NodeConnection<T>,
}

#[derive(Deserialize)]
struct NodeConnection<T> {
    page: Page<T>,
}

#[derive(Deserialize)]
struct OpenData {
    repository: NodeConnection<HeadFields>,
}

const CHECK: &str = "... on CheckRun { id name conclusion detailsUrl summary }";

#[derive(Deserialize)]
struct Commits {
    nodes: Vec<CommitNode>,
}
#[derive(Deserialize)]
struct CommitNode {
    commit: CheckedCommit,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckedCommit {
    oid: String,
    status_check_rollup: Option<Rollup>,
}
#[derive(Deserialize)]
struct Rollup {
    id: String,
    contexts: Page<Check>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    id: Option<String>,
    name: Option<String>,
    conclusion: Option<String>,
    details_url: Option<String>,
    summary: Option<String>,
}

struct Graph<'a>(&'a str);

impl Graph<'_> {
    async fn ask<T: DeserializeOwned>(
        &self,
        query: String,
        strings: &[(&str, &str)],
        number: Option<u64>,
    ) -> Result<T, String> {
        let mut args = vec![
            "api".into(),
            "graphql".into(),
            "--hostname".into(),
            "github.com".into(),
            "-f".into(),
            format!("query={query}"),
        ];
        for (key, value) in strings {
            args.extend(["-f".into(), format!("{key}={value}")]);
        }
        if let Some(number) = number {
            args.extend(["-F".into(), format!("number={number}")]);
        }
        let mut command = tokio::process::Command::new(self.0);
        command.args(args);
        let out = run_output_with_limit(self.0, &mut command, READ_LIMIT)
            .await
            .map_err(|error| match error {
                Error::Failed { stderr, .. } => reason(&stderr),
                e => e.to_string(),
            })?;
        let result: GraphRead<T> = serde_json::from_str(&out)
            .map_err(|error| format!("GitHub returned unreadable pull request data: {error}"))?;
        if let Some(error) = result.errors.into_iter().next() {
            return Err(error.message);
        }
        result
            .data
            .ok_or_else(|| "GitHub returned no pull request data".into())
    }

    async fn open(&self, repository: &str) -> Result<Vec<PullCommentHead>, String> {
        let key = checked_pull_key(repository, 1)?;
        let (owner, name) = key
            .repository
            .split_once('/')
            .expect("validated repository");
        let query = format!(
            "query($owner:String!,$name:String!,$cursor:String){{repository(owner:$owner,name:$name){{page:pullRequests(states:OPEN,first:50,after:$cursor){{{PAGE} nodes{{{PULL}}}}}}}}}"
        );
        let mut pulls = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut args = vec![("owner", owner), ("name", name)];
            if let Some(cursor) = &cursor {
                args.push(("cursor", cursor));
            }
            let data: OpenData = self.ask(query.clone(), &args, None).await?;
            let page = data.repository.page;
            for head in page.nodes {
                pulls.push(head.into_head(repository)?);
            }
            cursor = page.page_info.next(&mut seen)?;
            if cursor.is_none() {
                return Ok(pulls);
            }
        }
    }

    async fn read(&self, key: &PullKey, include_closed: bool) -> Result<PullComments, String> {
        let key = checked_pull_key(&key.repository, key.number)?;
        let (owner, name) = key
            .repository
            .split_once('/')
            .expect("validated repository");
        let thread = format!(
            "id path diffSide line startLine originalLine originalStartLine isResolved isOutdated comments(first:30){{{PAGE} nodes{{{REMARK} {INLINE_FIELDS}}}}}"
        );
        let review = format!("{REMARK} state");
        let query = format!(
            "query($owner:String!,$name:String!,$number:Int!){{viewer{{id login}} repository(owner:$owner,name:$name){{pullRequest(number:$number){{id {PULL} commits(last:1){{nodes{{commit{{oid statusCheckRollup{{id contexts(first:50){{{PAGE} nodes{{{CHECK}}}}}}}}}}}}} reviewThreads(first:30){{{PAGE} nodes{{{thread}}}}} reviews(first:50){{{PAGE} nodes{{{review}}}}} comments(first:50){{{PAGE} nodes{{{REMARK}}}}}}}}}}}"
        );
        let data: FeedbackData = self
            .ask(query, &[("owner", owner), ("name", name)], Some(key.number))
            .await?;
        let raw = data.repository.pull_request;
        let head = raw.head.into_head(&key.repository)?;
        if head.pull.key != key {
            return Err("GitHub returned a different pull request".into());
        }
        let mut result = PullComments {
            failures: Vec::new(),
            head,
            viewer: data.viewer,
            threads: Vec::new(),
            reviews: Vec::new(),
            comments: Vec::new(),
        };
        if result.head.state != PullState::Open && !include_closed {
            return Ok(result);
        }

        if let Some(node) = raw.commits.and_then(|mut c| c.nodes.pop()) {
            if node.commit.oid != result.head.head_commit {
                return Err("Pull request head changed during check refresh".into());
            }
            if let Some(rollup) = node.commit.status_check_rollup {
                for check in self
                    .all(
                        rollup.contexts,
                        &rollup.id,
                        "StatusCheckRollup",
                        "contexts",
                        CHECK,
                    )
                    .await?
                {
                    if check.conclusion.as_deref() == Some("FAILURE")
                        && let (Some(id), Some(name)) = (check.id, check.name)
                    {
                        result.failures.push(FailedCheck {
                            id,
                            name,
                            url: check
                                .details_url
                                .unwrap_or_else(|| result.head.pull.url.clone()),
                            summary: check
                                .summary
                                .unwrap_or_default()
                                .chars()
                                .take(500)
                                .collect(),
                        });
                    }
                }
            }
        }
        let threads = self
            .all(
                raw.review_threads,
                &raw.id,
                "PullRequest",
                "reviewThreads",
                &thread,
            )
            .await?;
        for thread in threads {
            let comments = self
                .all(
                    thread.comments,
                    &thread.id,
                    "PullRequestReviewThread",
                    "comments",
                    &format!("{REMARK} {INLINE_FIELDS}"),
                )
                .await?;
            let side = thread.location.side();
            let range = thread.location.range();
            let quote = comments.first().and_then(|first| {
                let (start, end) = range?;
                let lines = lines::quoted(
                    first.diff_hunk.as_deref()?,
                    side?,
                    (end - start + 1) as usize,
                );
                (!lines.is_empty()).then(|| lines.join("\n"))
            });
            result.threads.push(FeedbackThread {
                id: thread.id,
                path: thread.location.path,
                side,
                start_line: range.map(|(start, _)| start),
                end_line: range.map(|(_, end)| end),
                quote,
                resolved: thread.location.is_resolved,
                outdated: thread.location.is_outdated,
                comments: comments
                    .into_iter()
                    .filter(|c| {
                        c.pull_request_review
                            .as_ref()
                            .is_none_or(|review| review.state != "PENDING")
                    })
                    .collect(),
            });
        }
        result.reviews = self
            .all(raw.reviews, &raw.id, "PullRequest", "reviews", &review)
            .await?
            .into_iter()
            .filter(|review| {
                review
                    .state
                    .as_deref()
                    .is_some_and(|state| state != "PENDING")
            })
            .collect();
        result.comments = self
            .all(raw.comments, &raw.id, "PullRequest", "comments", REMARK)
            .await?;
        Ok(result)
    }

    async fn all<T: DeserializeOwned>(
        &self,
        page: Page<T>,
        id: &str,
        parent: &str,
        connection: &str,
        fields: &str,
    ) -> Result<Vec<T>, String> {
        let mut nodes = page.nodes;
        let mut page_info = page.page_info;
        let mut seen = HashSet::new();
        while let Some(cursor) = page_info.next(&mut seen)? {
            let page = self.next(id, &cursor, parent, connection, fields).await?;
            nodes.extend(page.nodes);
            page_info = page.page_info;
        }
        Ok(nodes)
    }

    async fn next<T: DeserializeOwned>(
        &self,
        id: &str,
        cursor: &str,
        parent: &str,
        connection: &str,
        fields: &str,
    ) -> Result<Page<T>, String> {
        let query = format!(
            "query($id:ID!,$cursor:String!){{node(id:$id){{... on {parent}{{page:{connection}(first:50,after:$cursor){{{PAGE} nodes{{{fields}}}}}}}}}}}"
        );
        let data: NodePage<T> = self
            .ask(query, &[("id", id), ("cursor", cursor)], None)
            .await?;
        Ok(data.node.page)
    }
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod tests;
