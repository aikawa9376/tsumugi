use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tsumugi_model::github::PullKey;
use tsumugi_model::{AgentPermissions, Session, Tree, Worktree};
use tsumugi_vcs::github::{self, PullCommentHead, Remote};

use crate::watch::Watched;

#[derive(Clone)]
pub(crate) struct Checkout {
    pub tree: Worktree,
    head_repository: Option<String>,
    remotes: Vec<Remote>,
}

impl Checkout {
    async fn new(tree: Worktree, remotes: Vec<Remote>) -> Self {
        let head_repository = match &tree.branch {
            Some(branch) => github::branch_repository(&tree.path, branch, &remotes).await,
            None => None,
        };
        Self {
            tree,
            head_repository,
            remotes,
        }
    }

    pub fn bases(&self) -> impl Iterator<Item = String> + '_ {
        self.remotes
            .iter()
            .map(|remote| remote.slug.to_ascii_lowercase())
    }

    fn same_branch(&self, head: &PullCommentHead) -> bool {
        self.tree.branch.as_deref() == Some(&head.head_branch)
    }

    pub fn matches(&self, head: &PullCommentHead) -> bool {
        self.same_branch(head)
            && self
                .head_repository
                .as_ref()
                .zip(head.head_repository.as_ref())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    fn matches_link(&self, head: &PullCommentHead, preferred: &[(PathBuf, String)]) -> bool {
        self.same_branch(head)
            && preferred
                .iter()
                .any(|(primary, branch)| primary == &self.tree.repo && branch == &head.head_branch)
            && (self.matches(head)
                || (self.head_repository.is_none()
                    && head.head_repository.as_ref().is_some_and(|repository| {
                        // The draft handoff pushes to the base repository itself.
                        repository.eq_ignore_ascii_case(&head.pull.key.repository)
                            && self
                                .remotes
                                .iter()
                                .any(|remote| remote.slug.eq_ignore_ascii_case(repository))
                    })))
    }
}

pub(crate) fn trees(tree: &Tree) -> Vec<Worktree> {
    let mut worktrees = tree
        .worktrees()
        .map(|node| &node.worktree)
        .filter(|tree| tree.branch.is_some())
        .cloned()
        .collect::<Vec<_>>();
    worktrees.sort_by(|a, b| a.path.cmp(&b.path));
    worktrees.dedup_by(|a, b| a.path == b.path);
    worktrees
}

pub(crate) async fn checkouts(trees: Vec<Worktree>) -> Vec<Checkout> {
    let mut remotes = BTreeMap::<PathBuf, Vec<Remote>>::new();
    let mut checkouts = Vec::new();
    for tree in trees {
        let remotes = match remotes.get(&tree.repo) {
            Some(remotes) => remotes.clone(),
            None => {
                let read = github::github_remotes(&tree.repo).await;
                remotes.insert(tree.repo.clone(), read.clone());
                read
            }
        };
        if !remotes.is_empty() {
            checkouts.push(Checkout::new(tree, remotes).await);
        }
    }
    checkouts
}

pub(crate) async fn verify(
    path: &Path,
    head: &PullCommentHead,
    preferred: &[(PathBuf, String)],
) -> bool {
    let Some(tree) = tsumugi_vcs::inspect(path)
        .await
        .filter(|tree| tree.path == path)
    else {
        return false;
    };
    let remotes = github::github_remotes(path).await;
    let checkout = Checkout::new(tree, remotes).await;
    checkout.matches(head) || checkout.matches_link(head, preferred)
}

pub(crate) fn choose<'a>(
    head: &PullCommentHead,
    checkouts: &'a [Checkout],
    preferred: &[(PathBuf, String)],
) -> Result<&'a Checkout, String> {
    let linked = checkouts
        .iter()
        .filter(|checkout| checkout.matches_link(head, preferred));
    let mut choices: Vec<_> = linked.collect();
    if choices.is_empty() {
        choices = checkouts
            .iter()
            .filter(|checkout| checkout.matches(head))
            .collect();
    }
    match choices.as_slice() {
        [one] => Ok(one),
        [] => Err("The pull request's head branch has no matching worktree".into()),
        _ => Err("More than one worktree matches the pull request's head branch".into()),
    }
}

pub(super) fn agent(watched: &Watched, worktree: &Path) -> Option<Session> {
    let host = watched.host();
    host.work()
        .tree()
        .tree()
        .worktrees()
        .find(|node| node.worktree.path == worktree)?
        .sessions
        .iter()
        .filter(|session| writable(session))
        .max_by_key(|session| (session.last_input_ms.or(session.started_ms), &session.id))
        .cloned()
}

pub(crate) fn writable(session: &Session) -> bool {
    if session.rest.is_some() {
        return false;
    }
    match &session.permissions {
        AgentPermissions::ReadOnly => false,
        AgentPermissions::Default => true,
        AgentPermissions::Custom(permissions) => {
            !matches!(permissions.as_ref(), tsumugi_model::CustomPermissions::Codex {
                sandbox_mode, ..
            } if sandbox_mode == "read-only")
        }
    }
}

pub(crate) fn projects(
    watched: &Watched,
    pull: &PullKey,
    head: Option<&PullCommentHead>,
    preferred: &[(PathBuf, String)],
    checkouts: &[Checkout],
) -> Vec<String> {
    let host = watched.host();
    let tree = host.work().tree();
    let holds = checkouts
        .iter()
        .filter(|checkout| {
            head.is_some_and(|head| {
                checkout.matches(head) || checkout.matches_link(head, preferred)
            })
        })
        .collect::<Vec<_>>();
    let mut projects = BTreeSet::new();
    for issue in &tree.local_issues {
        if tree.linked_pulls.get(&issue.id).is_some_and(|links| {
            links.iter().any(|link| {
                link.key.number == pull.number
                    && link.key.repository.eq_ignore_ascii_case(&pull.repository)
            })
        }) || issue.members.iter().any(|member| {
            holds
                .iter()
                .any(|checkout| checkout.tree.path == member.path)
        }) {
            projects.extend(issue.project.iter().cloned());
        }
    }
    for project in &tree.projects {
        if project.repositories.iter().any(|member| {
            member.environment.is_none()
                && holds.iter().any(|checkout| {
                    checkout.tree.repo == member.path || checkout.tree.path == member.path
                })
        }) {
            projects.insert(project.id.clone());
        }
    }
    projects.into_iter().collect()
}

#[cfg(test)]
#[test]
fn ci_repairs_use_the_latest_writable_session_only_in_the_matching_checkout() {
    use std::sync::{Arc, Mutex};
    use tsumugi_model::testing::{session, tree};
    use tsumugi_protocol::{Listed, TreeChange};
    let tree = tree()
        .session(session("old").cwd("/repo").started_ms(1))
        .session(session("recent").cwd("/repo").started_ms(2))
        .session(session("other").cwd("/other").started_ms(3))
        .build();
    let watched = Watched::new(
        Arc::new(Mutex::new(crate::work::Host::default())),
        Arc::new(|_, _| {}),
    );
    watched.record([TreeChange::Listed {
        listed: Box::new(Listed {
            tree,
            ..Default::default()
        }),
    }]);
    assert_eq!(agent(&watched, Path::new("/repo")).unwrap().id, "recent");
    assert!(agent(&watched, Path::new("/empty")).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::PullState;
    use tsumugi_model::github::{LinkedPull, PullStage};

    fn checkout(repo: &str, github: &str) -> Checkout {
        Checkout {
            tree: Worktree {
                path: Path::new(repo).join("work"),
                repo: repo.into(),
                branch: Some("topic".into()),
            },
            head_repository: Some(github.into()),
            remotes: Vec::new(),
        }
    }

    #[test]
    fn the_pull_request_head_must_match_the_checkout_and_a_saved_link_wins_over_another_clone() {
        let head = PullCommentHead {
            pull: LinkedPull {
                key: PullKey {
                    repository: "base/repo".into(),
                    number: 1,
                },
                title: "Change".into(),
                url: "https://github.com/base/repo/pull/1".into(),
                stage: Some(PullStage::Open),
                stale: false,
            },
            state: PullState::Open,
            head_repository: Some("fork/repo".into()),
            head_branch: "topic".into(),
            base_branch: "main".into(),
            head_commit: "commit".into(),
        };
        let base = checkout("/base", "base/repo");
        let fork = checkout("/fork", "FORK/repo");
        let other = checkout("/other-clone", "fork/repo");
        assert!(choose(&head, std::slice::from_ref(&base), &[]).is_err());
        assert_eq!(
            choose(&head, &[base.clone(), fork.clone()], &[])
                .unwrap()
                .tree
                .repo,
            Path::new("/fork")
        );
        let all = [base, fork, other];
        assert!(choose(&head, &all, &[]).is_err());
        assert_eq!(
            choose(&head, &all, &[(PathBuf::from("/fork"), "topic".into())])
                .unwrap()
                .tree
                .repo,
            Path::new("/fork")
        );
    }
}
