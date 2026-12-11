//! The agent's draft handoff. The work host decides what may be published.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tsumugi_model::Worktree;
use tsumugi_model::github::LinkedPull;
use tsumugi_vcs::{branch, git, github, inspect, worktree};

use super::{Context, directory};
use crate::delegation::store::Store;
use crate::delegation::{Code, Error, Result, Session, protocol};
use crate::gate;
use crate::local_issues::pulls::delivery_lock;
use crate::settings::Finish;

pub(in crate::delegation::service) async fn open(
    context: &Context,
    caller: &Session,
    asked: protocol::OpenPullRequest,
) -> Result<Value> {
    if asked.draft == Some(false) {
        return Err(refused("A session may only open a draft pull request"));
    }
    let dir = directory(caller, asked.dir)?;
    let inspected = inspect(&dir)
        .await
        .ok_or_else(|| refused("Choose a linked Git worktree"))?;
    let primary = worktree::primary(&dir).await.map_err(refused)?;
    if inspected.path == primary || tsumugi_vcs::linked_common_dir(&inspected.path).is_none() {
        return Err(refused(
            "Choose a linked worktree, outside the primary checkout",
        ));
    }
    // Two calls in the same repository must see the result of any previous
    // push and creation before they decide what to do.
    let lock = delivery_lock(&primary);
    let _handoff = lock.lock().await;
    let tree = inspect(&dir)
        .await
        .filter(|tree| tree.path == inspected.path && tree.repo == inspected.repo)
        .ok_or_else(|| refused("The worktree changed while waiting to publish"))?;
    let branch = tree
        .branch
        .as_deref()
        .ok_or_else(|| refused("Check out a branch before handing it off"))?;
    let cwd = canonical(&caller.cwd);
    let own = inspect(&cwd)
        .await
        .is_some_and(|work| work.path == tree.path);
    let owner = {
        let (caller, tree, primary) = (caller.id, tree.clone(), primary.clone());
        context
            .call(move |store| owner(store, caller, &cwd, &tree, &primary, own))
            .await?
    };
    let settings = context.settings()?;
    if settings.finish.of(&primary, owner.project.as_deref()) != Finish::PullRequest {
        return Err(refused(
            "This repository does not finish by pull request; the user can opt in under [finish]",
        ));
    }
    let path = &tree.path;
    if !git::changes(path)
        .await
        .map_err(|e| refused(e.to_string()))?
        .is_empty()
        || branch::operation(path).await.is_some()
    {
        return Err(refused(
            "Commit the worktree's changes and finish any Git operation before opening a draft",
        ));
    }
    let commit = worktree::head(path).await.map_err(refused)?;
    if worktree::branch_head(&primary, branch)
        .await
        .map_err(refused)?
        .as_deref()
        != Some(&commit)
    {
        return Err(refused(
            "The checked-out branch changed while preparing the handoff; try again",
        ));
    }
    let gate_key = gate::Key {
        primary: primary.clone(),
        commit: commit.clone(),
    };
    let require_pass = || {
        if settings.gate.of(&primary).is_some() {
            gate::gate().require_pass(&gate::folder(), &gate_key)
        } else {
            Ok(())
        }
    };
    require_pass().map_err(refused)?;
    let remote = github::remote(path)
        .await
        .ok_or_else(|| refused("The repository has no remote on GitHub"))?;
    let link = github::publish_draft(
        path,
        &remote,
        branch,
        &commit,
        &github::NewPull {
            base: asked.base,
            title: asked.title,
            body: asked.body,
            draft: true,
        },
        require_pass,
    )
    .await
    .map_err(|e| refused(e.to_string()))?;
    if let Some(issue) = owner.issue {
        keep(context, issue, primary, branch.to_owned(), commit, &link).await?;
    }
    Ok(json!({"number": link.key.number, "url": link.url}))
}

#[derive(Default)]
struct Owner {
    issue: Option<String>,
    project: Option<String>,
}

fn owner(
    store: &Store,
    caller: tsumugi_model::SessionId,
    cwd: &Path,
    tree: &Worktree,
    primary: &Path,
    own: bool,
) -> Result<Owner> {
    let issues = store.local_issue_records()?;
    let task = issues
        .iter()
        .filter(|i| i.project.is_some())
        .find(|i| i.record == Some(caller) || cwd.starts_with(canonical(&i.dir)));
    if let Some(task) = task {
        let leader = task.record == Some(caller);
        let member = task.members.iter().find(|m| {
            m.ready
                && canonical(&m.path) == tree.path
                && Some(m.branch.as_str()) == tree.branch.as_deref()
        });
        let project = task.project.as_deref().expect("project task");
        let allowed = if let Some(member) = member {
            store
                .project(project)?
                .member(&member.alias)
                .is_some_and(|repo| repo.environment.is_none() && canonical(&repo.path) == primary)
        } else {
            false
        };
        let Some(record) = task.record else {
            return Err(refused("The task has no active leader"));
        };
        if !task.state.is_active() || store.known(record)?.ended || !(leader || own) || !allowed {
            return Err(refused(
                "Hand off from your active task's worktree added with add_task_repository",
            ));
        }
        return Ok(Owner {
            issue: Some(task.id.clone()),
            project: task.project.clone(),
        });
    }
    if !own
        || issues
            .iter()
            .any(|i| i.project.is_some() && tree.path.starts_with(canonical(&i.dir)))
    {
        return Err(refused("A session may publish from its own worktree only"));
    }
    let issue = issues.iter().find(|i| {
        i.project.is_none()
            && (i.record == Some(caller) || i.attempts.iter().any(|a| a.record == Some(caller)))
    });
    Ok(Owner {
        issue: issue.map(|i| i.id.clone()),
        project: None,
    })
}

async fn keep(
    context: &Context,
    issue: String,
    primary: PathBuf,
    branch: String,
    commit: String,
    link: &LinkedPull,
) -> Result<()> {
    let kept = {
        let link = link.clone();
        context
            .call(move |store| store.keep_linked_pull(&issue, &primary, &branch, &commit, &link))
            .await
    };
    if let Err(error) = kept {
        return Err(Error::new(
            Code::Storage,
            format!(
                "Pull request #{} {} is open, but its link could not be saved: {error}. Retry to recover the link.",
                link.key.number, link.url
            ),
        ));
    }
    if let Err(error) = crate::local_issues::publish_at(&context.watched, &context.root).await {
        tracing::warn!(%error, "cannot publish the saved pull request link to clients");
    }
    Ok(())
}

fn canonical(path: &Path) -> PathBuf {
    tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

fn refused(text: impl Into<String>) -> Error {
    Error::new(Code::Refused, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::service::fixtures::conversation_watch;

    #[tokio::test]
    async fn a_ready_draft_request_is_refused_before_looking_at_the_directory() {
        let (dir, context, caller, _) = conversation_watch("review");
        let error = open(
            &context,
            &caller,
            protocol::OpenPullRequest {
                title: "Deliver".into(),
                body: String::new(),
                dir: Some(dir.path().join("missing")),
                draft: Some(false),
                base: None,
            },
        )
        .await
        .unwrap_err();
        assert!(error.message.contains("draft"), "{error}");
    }

    #[tokio::test]
    async fn a_primary_checkout_and_another_worktree_are_refused_before_looking_for_github() {
        let (dir, context, mut caller, _) = conversation_watch("review");
        let primary = dir.path().join("repo");
        let work = dir.path().join("work");
        std::fs::create_dir(&primary).unwrap();
        git(&primary, &["init", "-q", "-b", "main"]);
        git(&primary, &["commit", "--allow-empty", "-qm", "initial"]);
        git(
            &primary,
            &["worktree", "add", "-qb", "feature", work.to_str().unwrap()],
        );
        let asked = |path| protocol::OpenPullRequest {
            title: "Deliver".into(),
            body: String::new(),
            dir: Some(path),
            draft: None,
            base: None,
        };
        assert!(
            open(&context, &caller, asked(primary))
                .await
                .unwrap_err()
                .message
                .contains("linked worktree")
        );
        assert!(
            open(&context, &caller, asked(work.clone()))
                .await
                .unwrap_err()
                .message
                .contains("own worktree")
        );
        caller.cwd = work.clone();
        assert!(
            open(&context, &caller, asked(work))
                .await
                .unwrap_err()
                .message
                .contains("finish")
        );
    }

    #[tokio::test]
    async fn only_the_task_repository_worktree_can_use_the_project_opt_in() {
        use std::sync::Arc;
        use tsumugi_model::{NewLocalIssue, SessionId};
        let (dir, mut context, mut leader, _) = conversation_watch("leader");
        let primary = dir.path().join("repo");
        let task_dir = dir.path().join("task");
        let work = task_dir.join("api");
        let parallel = task_dir.join("api-parallel");
        std::fs::create_dir(&primary).unwrap();
        std::fs::create_dir(&task_dir).unwrap();
        git(&primary, &["init", "-q", "-b", "main"]);
        git(&primary, &["commit", "--allow-empty", "-qm", "initial"]);
        git(
            &primary,
            &["worktree", "add", "-qb", "feature", work.to_str().unwrap()],
        );
        git(
            &primary,
            &[
                "worktree",
                "add",
                "-qb",
                "parallel",
                parallel.to_str().unwrap(),
            ],
        );
        leader.cwd = task_dir.clone();
        context.settings = Arc::new(|| {
            crate::settings::Settings::parse(
                "[[finish.projects]]\nproject = 'p1'\nfinish = 'pull_request'",
            )
            .map_err(|e| e.to_string())
        });
        let id = SessionId::new().to_string();
        let leader_id = leader.id;
        let worker = context
            .call({
                let (primary, work, parallel) = (primary.clone(), work.clone(), parallel.clone());
                let base = worktree::head(&work).await.unwrap();
                move |store| {
                    store.create_project("p1", "A project", "")?;
                    store.add_project_repository("p1", "api", &primary, None)?;
                    store.add_local_issue(NewLocalIssue {
                        id: id.clone(),
                        dir: task_dir,
                        title: "Deliver".into(),
                        body: "Work".into(),
                        project: Some("p1".into()),
                        priority: Default::default(),
                        after: vec![],
                        bot: None,
                    })?;
                    store.start_local_issue(&id)?;
                    store.claim_local_issues()?;
                    store.attach_local_issue(&id, leader_id)?;
                    store.claim_task_member(&id, "api", &work, "feature")?;
                    store.settle_task_member(&id, "api", Ok(&base))?;
                    let id = crate::delegation::service::fixtures::register(
                        store,
                        tsumugi_model::Agent::Codex,
                        "worker",
                        &parallel,
                    );
                    store.known(id)
                }
            })
            .await
            .unwrap();
        let request = |dir| protocol::OpenPullRequest {
            title: "Deliver".into(),
            body: String::new(),
            dir,
            draft: None,
            base: None,
        };
        let error = open(&context, &worker, request(None)).await.unwrap_err();
        assert!(
            error.message.contains("added with add_task_repository"),
            "{error}"
        );
        let error = open(&context, &leader, request(Some(work.clone())))
            .await
            .unwrap_err();
        assert!(error.message.contains("no remote on GitHub"), "{error}");
        let worker = Session {
            cwd: work.clone(),
            ..worker
        };
        let error = open(&context, &worker, request(None)).await.unwrap_err();
        assert!(error.message.contains("no remote on GitHub"), "{error}");
        std::fs::write(work.join("untracked"), "changes").unwrap();
        let error = open(&context, &leader, request(Some(work)))
            .await
            .unwrap_err();
        assert!(
            error.message.contains("Commit the worktree's changes"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn two_calls_for_the_same_repository_serialize_the_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let first = delivery_lock(dir.path()).lock_owned().await;
        let second = delivery_lock(dir.path());
        assert!(second.try_lock().is_err());
        drop(first);
        assert!(second.try_lock().is_ok());
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
