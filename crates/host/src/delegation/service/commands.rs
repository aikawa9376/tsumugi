//! The commands a session's agent sends that change or read what Tsumugi
//! keeps: its timeline, its name, its end, and the sessions it opens or lists.
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;
use tsumugi_model::Agent;
use tsumugi_model::timeline::{Entry, Timeline, mirror};
use tsumugi_term::tags;

use super::Context;
use super::serve::answer;
use crate::delegation::store::{Asker, Store};
use crate::delegation::{Code, Error, Result, Session, protocol};
use crate::local_issues::{IssueQueue, TaskLaunch};
use crate::starting::Stage;
use crate::usage_guard::{Alternative, Held, Moved, Shortage, Standing, Verdict};

pub(super) mod pull_request;
pub(super) mod pull_request_comments;

pub(super) async fn project_secrets(
    context: &Context,
    caller: &Session,
    args: Option<protocol::RunWithSecrets>,
) -> Result<Value> {
    use crate::project_secrets::{Run, Store as Secrets};
    let terminal = caller
        .terminal
        .ok_or_else(|| Error::new(Code::Refused, "A session terminal is required"))?;
    let mut work = crate::catch_up::tree_work(&context.watched);
    let id = caller.id;
    let root = crate::projects::projects_root();
    let store = Secrets::here();
    let start = caller.started_dir().to_owned();
    let (project, project_name, roots) = context
        .call(move |db| {
            work.projects = db.projects()?;
            for project in &mut work.projects {
                project.folder = root.join(&project.id);
                crate::bots::homed(project, &root);
            }
            work.local_issues = db.local_issues()?;
            let missing = || Error::new(Code::Refused, "This session has no project");
            let session = work
                .sessions()
                .iter()
                .find(|s| s.delegation == Some(id))
                .ok_or_else(missing)?;
            let project = work.project_of(session).ok_or_else(missing)?;
            let mut roots = Vec::new();
            for member in project
                .repositories
                .iter()
                .filter(|m| m.environment.is_none())
            {
                roots.push(member.path.clone());
                roots.extend(
                    work.tree()
                        .worktrees()
                        .filter(|w| w.worktree.repo == member.path)
                        .map(|w| w.worktree.path.clone()),
                );
            }
            for issue in &work.local_issues {
                if issue.project.as_ref() == Some(&project.id)
                    && (issue.session.as_ref() == Some(&session.id)
                        || session.started_dir().starts_with(&issue.dir))
                {
                    roots.push(issue.dir.clone());
                }
            }
            for bot in &project.bots {
                if session.started_as.as_ref() == Some(&bot.id)
                    || session.home_chat.as_ref() == Some(&bot.id)
                {
                    roots.push(bot.home.clone());
                }
            }
            // A move can change the repository used by project_of, but it
            // cannot grant a session access to another project's entries.
            if crate::project_secrets::within_project(&start, &roots).is_none() {
                return Err(Error::new(
                    Code::Refused,
                    "This session started outside the project",
                ));
            }
            Ok((project.id.clone(), project.name.clone(), roots))
        })
        .await?;
    let refused = |message| Error::new(Code::Refused, message);
    let Some(args) = args else {
        let entries = tokio::task::spawn_blocking(move || store.list(&project))
            .await
            .map_err(|_| Error::new(Code::Storage, "Cannot list project entries"))?
            .map_err(refused)?;
        return answer(entries);
    };
    let run = Run {
        project_name,
        agent: caller.agent,
        store,
        project,
        roots,
        cwd: caller.cwd.clone(),
        session: tsumugi_model::daemon::hex(terminal),
        name: caller.name.clone(),
        read_only: crate::permissions::read_only(&caller.permissions),
    };
    let watched = context.watched.clone();
    run.execute(args, move || watched.relist())
        .await
        .map_err(refused)
}

/// The id of the bot `caller` was started as or opened as the Home Chat of,
/// as its session is tagged.
pub(super) fn tagged_bot(context: &Context, caller: &Session) -> Option<String> {
    context
        .watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.delegation == Some(caller.id))
        .and_then(|s| s.started_as.clone().or_else(|| s.home_chat.clone()))
}

async fn issue_project(context: &Context, caller: &Session) -> Result<Option<String>> {
    let bot = tagged_bot(context, caller);
    let caller = caller.clone();
    context
        .call(move |store| {
            if let Some(id) = bot {
                return Ok(Some(store.bot(&id)?.project));
            }
            if let Some(bot) = store.bot_of_home_chat(&caller)? {
                return Ok(Some(bot.project));
            }
            let issues = store.local_issues()?;
            let task = issues
                .iter()
                .filter(|i| i.project.is_some())
                .find(|i| i.record == Some(caller.id))
                .or_else(|| {
                    issues.iter().find(|i| {
                        i.project.is_some()
                            && (caller.started_dir().starts_with(&i.dir)
                                || caller.cwd.starts_with(&i.dir))
                    })
                });
            Ok(task.and_then(|i| i.project.clone()))
        })
        .await
}

fn check_project(own: Option<&str>, project: Option<&str>) -> Result<()> {
    if own.is_some() && own != project {
        return Err(Error::new(
            Code::Refused,
            "This issue belongs to another project. Ask the user to operate on it from the Issues window.",
        ));
    }
    Ok(())
}

async fn check_issue(context: &Context, caller: &Session, issue: &str) -> Result<()> {
    if let Some(own) = issue_project(context, caller).await? {
        let issue = issue.to_owned();
        context
            .call(move |store| {
                check_project(
                    Some(&own),
                    store.local_issue_named(&issue)?.1.project.as_deref(),
                )
            })
            .await?;
    }
    Ok(())
}

struct IssueScope {
    own: Option<String>,
    filter: Option<String>,
    names: std::collections::HashMap<String, String>,
}

impl IssueScope {
    fn read(store: &Store, own: Option<String>, named: Option<String>, all: bool) -> Result<Self> {
        let filter = match named {
            Some(name) => Some(store.project_named(&name)?.id),
            None if all => None,
            None => own.clone(),
        };
        let names = if own.is_some() && own != filter {
            store
                .projects()?
                .into_iter()
                .map(|p| (p.id, p.name))
                .collect()
        } else {
            Default::default()
        };
        Ok(Self { own, filter, names })
    }

    fn includes(&self, issue: &tsumugi_model::LocalIssue) -> bool {
        self.filter.is_none() || issue.project == self.filter
    }
}

/// Save an issue for a directory, or as a task of the project the caller
/// names or whose task's folder the directory is in.
pub(super) async fn create_local_issue(
    context: &Context,
    caller: &Session,
    asked: protocol::CreateLocalIssue,
) -> Result<Value> {
    create_local_issue_in(
        context,
        &caller.cwd,
        issue_project(context, caller).await?,
        asked,
    )
    .await
}

/// [`create_local_issue`] for one that works in `cwd`, which a relative or
/// missing directory is taken from.
pub(super) async fn create_local_issue_in(
    context: &Context,
    cwd: &std::path::Path,
    own: Option<String>,
    asked: protocol::CreateLocalIssue,
) -> Result<Value> {
    let dir = asked.dir.unwrap_or_else(|| cwd.to_path_buf());
    let dir = if dir.is_absolute() {
        dir
    } else {
        cwd.join(dir)
    };
    let dir = tsumugi_sys::fs::canonicalize(&dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| {
            Error::new(
                Code::Invalid,
                "Choose an existing working directory on the work machine",
            )
        })?;
    let id = tsumugi_model::SessionId::new().to_string();
    let (project, bot) = {
        let (named, dir, bot) = (asked.project, dir.clone(), asked.bot);
        context
            .call(move |store| {
                let project = match named {
                    Some(named) => store.project_named(&named).map(|p| Some(p.id))?,
                    None => task_holding(store, &dir)?.and_then(|task| task.project),
                };
                if project.is_some() {
                    check_project(own.as_deref(), project.as_deref())?;
                }
                let bot = match (&project, bot) {
                    (Some(project), Some(bot)) => Some(store.bot_named(project, &bot)?.id),
                    (None, Some(_)) => {
                        return Err(Error::new(
                            Code::Invalid,
                            "Only a task of a project is led by a bot; name the project",
                        ));
                    }
                    (_, None) => None,
                };
                Ok((project, bot))
            })
            .await?
    };
    // A project's task is worked in the folder the work host keeps for it,
    // as one saved from the window or the command line is.
    let dir = match &project {
        Some(project) => {
            let folder = crate::projects::task_folder(project, &id);
            std::fs::create_dir_all(&folder).map_err(|error| {
                Error::new(
                    Code::Storage,
                    format!("cannot make {}: {error}", folder.display()),
                )
            })?;
            tsumugi_sys::fs::canonicalize(&folder).unwrap_or(folder)
        }
        None => dir,
    };
    let issue = tsumugi_model::NewLocalIssue {
        project,
        id,
        dir,
        title: asked.title,
        body: asked.body,
        priority: asked.priority.unwrap_or_default(),
        after: asked.after,
        bot,
    };
    let folder = issue.project.is_some().then(|| issue.dir.clone());
    let saved = context
        .call(move |store| {
            let id = issue.id.clone();
            store.add_local_issue(issue)?;
            store
                .local_issues()?
                .into_iter()
                .find(|issue| issue.id == id)
                .ok_or_else(|| Error::new(Code::Storage, "The saved issue could not be read"))
        })
        .await;
    if saved.is_err()
        && let Some(folder) = folder
    {
        // Nothing was saved, so the folder made for it holds nothing.
        let _ = std::fs::remove_dir(folder);
    }
    answer(saved?)
}

/// The session whose tool queues a task, as the task's requester: with its
/// bot when it is that bot's Home Chat.
async fn asker_of(context: &Context, caller: &Session) -> Result<Asker> {
    let caller = caller.clone();
    context
        .call(move |store| {
            let bot = store.bot_of_home_chat(&caller)?.map(|bot| bot.id);
            Ok(Asker {
                session: caller.id,
                bot,
            })
        })
        .await
}

pub(super) async fn start_local_issue(
    context: &Context,
    caller: &Session,
    asked: protocol::StartLocalIssue,
) -> Result<Value> {
    check_issue(context, caller, &asked.issue).await?;
    let asker = asker_of(context, caller).await?;
    queue_saved_task(context, Some(asker), asked).await
}

/// Queue a saved task for `asker`, or for none: a task the user is only
/// shown, as one an external client starts.
pub(super) async fn queue_saved_task(
    context: &Context,
    asker: Option<Asker>,
    asked: protocol::StartLocalIssue,
) -> Result<Value> {
    let queue = queue_for(
        IssueQueue::new(&context.watched, context.root.clone(), context.settings()?),
        asker,
    );
    let (number, issue) = queue
        .start_saved_task(
            asked.issue,
            TaskLaunch {
                leader: asked.launch,
                worker: asked.worker,
                bot: asked.bot,
            },
        )
        .await?;
    queued_issue(context, number, issue).await
}

pub(super) async fn start_task(
    context: &Context,
    caller: &Session,
    mut asked: protocol::StartTask,
) -> Result<Value> {
    if let Some(own) = issue_project(context, caller).await? {
        let named = asked.project;
        asked.project = context
            .call(move |store| {
                let project = store.project_named(&named)?;
                check_project(Some(&own), Some(&project.id))?;
                Ok(project.id)
            })
            .await?;
    }
    let asker = asker_of(context, caller).await?;
    queue_new_task(context, Some(asker), asked).await
}

/// Save and queue a new task for `asker`, or for none.
pub(super) async fn queue_new_task(
    context: &Context,
    asker: Option<Asker>,
    asked: protocol::StartTask,
) -> Result<Value> {
    let queue = queue_for(
        IssueQueue::new(&context.watched, context.root.clone(), context.settings()?),
        asker,
    );
    let issue = tsumugi_model::NewLocalIssue {
        id: tsumugi_model::SessionId::new().to_string(),
        dir: Default::default(),
        title: asked.title,
        body: asked.body,
        project: Some(asked.project),
        priority: asked.priority,
        after: asked.after,
        bot: asked.bot,
    };
    let (number, issue) = queue.start_task(issue, asked.launch, asked.worker).await?;
    queued_issue(context, number, issue).await
}

fn queue_for(queue: IssueQueue<'_>, asker: Option<Asker>) -> IssueQueue<'_> {
    match asker {
        Some(asker) => queue.asked_by(asker),
        None => queue,
    }
}

async fn queued_issue(
    context: &Context,
    number: u64,
    issue: tsumugi_model::LocalIssue,
) -> Result<Value> {
    let all = context.call(|store| store.numbered_local_issues()).await?;
    let mut result =
        serde_json::json!({"issue": crate::local_issues::summary_view(number, &issue, &all)});
    if issue.project.is_some()
        && let Ok(settings) = context.settings()
        && let Some(note) = crate::delegation::budget::Limits::default()
            .resolve(&settings.delegation)
            .launch_note()
    {
        result["usage_note"] = serde_json::Value::String(note);
    }
    Ok(result)
}

/// The task of a project whose folder holds `dir`: the one its leader and
/// workers work in.
pub(super) fn task_holding(
    store: &crate::delegation::store::Store,
    dir: &std::path::Path,
) -> Result<Option<tsumugi_model::LocalIssue>> {
    Ok(store
        .local_issues()?
        .into_iter()
        .find(|issue| issue.project.is_some() && dir.starts_with(&issue.dir)))
}

/// The local issues of the environment, narrowed by state, directory and
/// project.
pub(super) async fn local_issues(
    context: &Context,
    caller: &Session,
    asked: protocol::LocalIssues,
) -> Result<Value> {
    local_issues_in(
        context,
        &caller.cwd,
        issue_project(context, caller).await?,
        asked,
    )
    .await
}

/// [`local_issues`] for one that works in `cwd`, which a relative directory
/// is taken from.
pub(super) async fn local_issues_in(
    context: &Context,
    cwd: &std::path::Path,
    own: Option<String>,
    asked: protocol::LocalIssues,
) -> Result<Value> {
    let state = asked
        .state
        .as_deref()
        .map(|word| {
            tsumugi_model::LocalIssueState::parse(word).ok_or_else(|| {
                Error::new(
                    Code::Invalid,
                    format!("{word} is no state of a local issue"),
                )
            })
        })
        .transpose()?;
    let dir = asked.dir.map(|dir| {
        let dir = cwd.join(dir);
        tsumugi_sys::fs::canonicalize(&dir).unwrap_or(dir)
    });
    let (scope, all, links) = context
        .call(move |store| {
            Ok((
                IssueScope::read(store, own, asked.project, asked.all_projects)?,
                store.numbered_local_issues()?,
                store.linked_pulls()?,
            ))
        })
        .await?;
    let mut listed: Vec<&(u64, tsumugi_model::LocalIssue)> = all
        .iter()
        .filter(|(_, issue)| issue.hidden == asked.hidden)
        .filter(|(_, issue)| state.is_none_or(|state| issue.state == state))
        .filter(|(_, issue)| dir.as_ref().is_none_or(|dir| issue.dir.starts_with(dir)))
        .filter(|(_, issue)| scope.includes(issue))
        .collect();
    // The order the issues are to be worked in; the sort keeps the order of
    // saving within one priority.
    listed.sort_by_key(|(_, issue)| issue.priority);
    let issues: Vec<Value> = listed
        .into_iter()
        .map(|(number, issue)| {
            let view = crate::local_issues::summary_view(*number, issue, &all);
            issue_with_pulls(&scope, issue, view, links.get(&issue.id))
        })
        .collect();
    Ok(serde_json::json!({"issues": issues}))
}

/// One local issue, with its request.
pub(super) async fn local_issue(
    context: &Context,
    caller: Option<&Session>,
    asked: protocol::ReadLocalIssue,
) -> Result<Value> {
    let own = match caller {
        Some(c) => issue_project(context, c).await?,
        None => None,
    };
    let (scope, number, issue, all, mut links) = context
        .call(move |store| {
            let scope = IssueScope::read(store, own, asked.project, asked.all_projects)?;
            let (number, issue) = store.local_issue_named(&asked.issue)?;
            if !scope.includes(&issue) {
                return Err(Error::new(
                    Code::Refused,
                    "This issue is outside the requested project",
                ));
            }
            Ok((
                scope,
                number,
                issue,
                store.numbered_local_issues()?,
                store.linked_pulls()?,
            ))
        })
        .await?;
    let pulls = links.remove(&issue.id);
    let view = crate::local_issues::view(number, &issue, &all);
    Ok(serde_json::json!({"issue": issue_with_pulls(&scope, &issue, view, pulls.as_ref())}))
}

fn issue_with_pulls(
    scope: &IssueScope,
    issue: &tsumugi_model::LocalIssue,
    mut view: Value,
    pulls: Option<&Vec<tsumugi_model::github::LinkedPull>>,
) -> Value {
    if scope.own.is_some() && scope.own != issue.project {
        view["foreign"] = Value::Bool(true);
        view["project_name"] =
            serde_json::json!(issue.project.as_ref().and_then(|id| scope.names.get(id)));
    }
    if let Some(pulls) = pulls {
        view["linked_pulls"] = serde_json::json!(pulls);
    }
    view
}

/// Change an issue's priority or the issues it follows. It starts nothing,
/// so an agent may do it.
pub(super) async fn order_local_issue(
    context: &Context,
    caller: &Session,
    asked: protocol::OrderLocalIssue,
) -> Result<Value> {
    check_issue(context, caller, &asked.issue).await?;
    let (number, issue, all) = context
        .call(move |store| {
            let (number, issue) =
                store.set_local_issue_order(&asked.issue, asked.priority, asked.after)?;
            Ok((number, issue, store.numbered_local_issues()?))
        })
        .await?;
    Ok(serde_json::json!({"issue": crate::local_issues::summary_view(number, &issue, &all)}))
}

/// Close, mark done, reopen, cancel, hide or unhide a local issue.
pub(super) async fn change_local_issue(
    context: &Context,
    caller: &Session,
    action: tsumugi_model::LocalIssueAction,
    asked: protocol::LocalIssueName,
) -> Result<Value> {
    check_issue(context, caller, &asked.issue).await?;
    use tsumugi_model::LocalIssueAction as Action;
    if !matches!(
        action,
        Action::Close
            | Action::Done
            | Action::Reopen
            | Action::Cancel
            | Action::Hide
            | Action::Unhide
    ) {
        return Err(Error::new(
            Code::Refused,
            format!("This tool cannot {} a local issue", action.word()),
        ));
    }
    let (number, issue, all) = context
        .call(move |store| {
            let (number, issue) = store.act_on_local_issue(&asked.issue, action)?;
            Ok((number, issue, store.numbered_local_issues()?))
        })
        .await?;
    Ok(serde_json::json!({"issue": crate::local_issues::summary_view(number, &issue, &all)}))
}

/// The project a command names by `dir`, or else the caller's: the root of
/// the workspace holding the directory.
async fn project_of(
    caller: &Session,
    dir: Option<std::path::PathBuf>,
) -> Result<std::path::PathBuf> {
    project_in(&caller.cwd, dir).await
}

async fn project_in(
    cwd: &std::path::Path,
    dir: Option<std::path::PathBuf>,
) -> Result<std::path::PathBuf> {
    let dir = dir.unwrap_or_else(|| cwd.to_path_buf());
    let dir = if dir.is_absolute() {
        dir
    } else {
        cwd.join(dir)
    };
    let dir = tsumugi_sys::fs::canonicalize(&dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| {
            Error::new(
                Code::Invalid,
                "Choose an existing directory on the work machine",
            )
        })?;
    Ok(crate::projects::resource_owner(&dir).await)
}

/// A worktree of a repository of the task `asked` names, or the task the
/// caller leads: the one whose folder it works in.
pub(super) async fn add_task_repository(
    context: &Context,
    caller: &Session,
    asked: protocol::AddTaskRepository,
) -> Result<Value> {
    let task = match asked.task {
        Some(task) => task,
        None => {
            let cwd = caller.cwd.clone();
            context
                .call(move |store| task_holding(store, &cwd))
                .await?
                .map(|task| task.id)
                .ok_or_else(|| {
                    Error::new(
                        Code::Invalid,
                        "You lead no task of a project here; name the task",
                    )
                })?
        }
    };
    let settings = context.settings()?;
    let host = crate::starting::Host {
        daemon: &context.daemon,
        root: &context.root,
        program: &context.program,
    };
    let member = crate::projects::add_to_task(host, &settings, task, asked.repository).await?;
    if let Err(error) = crate::local_issues::publish(&context.watched).await {
        tracing::warn!("cannot publish the issues: {error}");
    }
    context.watched.relist();
    Ok(serde_json::json!({"worktree": crate::projects::member_view(&member)}))
}

pub(super) async fn obsidian_vault(asked: protocol::ObsidianVault) -> Result<Value> {
    let resolved = crate::obsidian_vault::lookup(asked.intent)
        .await
        .map_err(Error::storage)?;
    answer(resolved)
}

/// What the user keeps in the project that holds `words`, each said to
/// exist or not when it is a path on this machine.
pub(super) async fn resources(
    context: &Context,
    caller: &Session,
    asked: protocol::Resources,
) -> Result<Value> {
    resources_in(context, &caller.cwd, asked).await
}

/// [`resources`] for one that works in `cwd`, which a relative or missing
/// directory is taken from.
pub(super) async fn resources_in(
    context: &Context,
    cwd: &std::path::Path,
    asked: protocol::Resources,
) -> Result<Value> {
    let project = project_in(cwd, asked.dir).await?;
    let (project, kept) = context
        .call(move |store| {
            let owner = store.resource_owner(&project)?;
            let resources = store.resources(Some(&owner))?;
            Ok((owner, resources))
        })
        .await?;
    let query = asked.query.unwrap_or_default();
    let listed: Vec<Value> = kept
        .iter()
        .filter(|resource| resource.matches(&query))
        .map(|resource| {
            let path = resource.reach() == tsumugi_model::Reach::Path;
            serde_json::json!({
                "id": resource.id,
                "title": resource.title(),
                "target": resource.target,
                "kind": resource.reach(),
                "note": resource.note,
                "memo": resource.is_memo(),
                "exists": path.then(|| std::path::Path::new(&resource.target).exists()),
            })
        })
        .collect();
    Ok(serde_json::json!({"project": project, "resources": listed}))
}

/// Keep a path or an address in the caller's project, a relative path
/// as one of the caller's directory.
pub(super) async fn add_resource(
    context: &Context,
    caller: &Session,
    asked: protocol::AddResource,
) -> Result<Value> {
    let project = project_of(caller, asked.dir).await?;
    let target = asked.target.trim().to_owned();
    let target = match tsumugi_model::Reach::of(&target) {
        tsumugi_model::Reach::Path if !std::path::Path::new(&target).is_absolute() => {
            caller.cwd.join(&target).to_string_lossy().into_owned()
        }
        _ => target,
    };
    let new = tsumugi_model::NewResource {
        id: tsumugi_model::SessionId::new().to_string(),
        project,
        target,
        label: asked.label,
        note: asked.note,
    };
    let kept = context.call(move |store| store.add_resource(new)).await?;
    answer(kept)
}

/// Stop keeping the resource of `asked`'s id.
pub(super) async fn remove_resource(
    context: &Context,
    asked: protocol::RemoveResource,
) -> Result<Value> {
    let resource = context
        .call(move |store| {
            let resource = store
                .resources(None)?
                .into_iter()
                .find(|resource| resource.id == asked.id);
            store.remove_resource(&asked.id)?;
            Ok(resource)
        })
        .await?;
    // A memo's file is the project's own data, which goes with it.
    if let Some(resource) = resource {
        crate::resources::forget_memo_file(
            &crate::paths::data_dir(),
            &resource.id,
            &resource.target,
        );
    }
    answer(serde_json::json!({"removed": true}))
}

/// Change what the caller's worktree, or the one named, says of how its work
/// stands as its agent asks, and tell what it now says; nothing is changed
/// when nothing is asked.
pub(super) async fn worktree_checkpoint(
    context: &Context,
    caller: &Session,
    asked: protocol::WorktreeCheckpoint,
) -> Result<Value> {
    use tsumugi_model::{Set, WorktreeStatus};
    let dir = match &asked.dir {
        Some(dir) if dir.is_absolute() => dir.clone(),
        Some(dir) => caller.cwd.join(dir),
        None => caller.cwd.clone(),
    };
    let worktree = tsumugi_sys::fs::canonicalize(&dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| Error::new(Code::Invalid, format!("{} is no directory", dir.display())))?;
    let comment = match (&asked.comment, asked.clear_comment) {
        (Some(_), true) => {
            return Err(Error::new(
                Code::Invalid,
                "comment and clear_comment are both given",
            ));
        }
        (Some(text), _) => Set::To(tsumugi_model::comment_of(text)),
        (None, true) => Set::Clear,
        (None, false) => Set::Keep,
    };
    let status = match (&asked.status, asked.clear_status) {
        (Some(_), true) => {
            return Err(Error::new(
                Code::Invalid,
                "status and clear_status are both given",
            ));
        }
        (Some(word), _) => Set::To(WorktreeStatus::parse(word).ok_or_else(|| {
            Error::new(
                Code::Invalid,
                format!("{word} is no status; use todo, in-progress, in-review or completed"),
            )
        })?),
        (None, true) => Set::Clear,
        (None, false) => Set::Keep,
    };
    let acts = asked.acts_on_a_worktree();
    let now = crate::delegation::now_ms();
    let said = context
        .call(move |store| {
            if acts {
                return store.set_checkpoint(&worktree, comment, status, now);
            }
            Ok(store
                .checkpoints()?
                .into_iter()
                .find(|c| c.worktree == worktree)
                .unwrap_or_else(|| tsumugi_model::Checkpoint {
                    worktree,
                    comment: String::new(),
                    status: None,
                    noted: String::new(),
                    updated_ms: 0,
                }))
        })
        .await?;
    answer(serde_json::json!({
        "line": said.line(),
        "comment": said.comment,
        "status": said.status.map(WorktreeStatus::word),
    }))
}

/// Make the changes the caller's agent asks of its timeline and journal
/// them; the trees as they now stand, with each change that could not be
/// made. A call none of whose changes could be made is refused and left out
/// of the journal.
pub(super) async fn record_timeline(
    context: &Context,
    caller: &Session,
    asked: protocol::TimelineTasks,
) -> Result<Value> {
    if asked.ops.is_empty() {
        return Err(Error::new(Code::Invalid, "ops names no change to make"));
    }
    if let Some(id) = asked.ops.iter().find_map(|op| {
        let parent = match op {
            tsumugi_model::timeline::Op::Add { parent, .. } => parent.as_deref(),
            _ => None,
        };
        [Some(op.id()), parent]
            .into_iter()
            .flatten()
            .find(|id| mirror::reserved(id))
    }) {
        return Err(Error::new(
            Code::Invalid,
            format!(
                "{id} is a task Tsumugi keeps of your own plan tool: ids beginning {} are not yours to use",
                mirror::PREFIX
            ),
        ));
    }
    let code = caller.code.clone();
    let cwd = caller.cwd.clone();
    context
        .call(move |store| {
            let mut timeline = Timeline::replay(&store.timeline_of(&code)?);
            // The plan written on purpose is the only one: the tree followed
            // from the agent's own tool goes in the same step.
            let retired = timeline.task(mirror::TOP).is_some();
            let mut ops = asked.ops;
            if retired {
                ops.insert(
                    0,
                    tsumugi_model::timeline::Op::Remove {
                        id: mirror::TOP.into(),
                    },
                );
            }
            let entry = Entry {
                order: None,
                at_ms: crate::delegation::now_ms(),
                ops,
            };
            let (refused, latest) = timeline.apply_with_note(&entry);
            if refused.len() == entry.ops.len() - usize::from(retired) {
                return Err(Error::new(
                    Code::Invalid,
                    format!(
                        "no change could be made:
{}",
                        refused.join(
                            "
"
                        )
                    ),
                ));
            }
            store.record_timeline(&code, &entry)?;
            if let Some(note) = latest {
                let worktree = tsumugi_sys::fs::canonicalize(&cwd).unwrap_or(cwd);
                store.note_checkpoint(&worktree, &tsumugi_model::comment_of(note))?;
            }
            let mut answer = timeline.text();
            if !refused.is_empty() {
                answer.push_str(
                    "
Not made:
",
                );
                answer.push_str(&refused.join(
                    "
",
                ));
            }
            Ok(Value::String(answer))
        })
        .await
}

/// Name the caller's session as its agent asks, in its tags, which the tree
/// shows, and in its record. A name a person gave is kept, and so is every
/// name while the user has switched renaming off. Its agent is not told
/// with its own command, which would have to be typed while it works.
pub(super) async fn rename(
    context: &Context,
    caller: &Session,
    asked: protocol::Rename,
) -> Result<Value> {
    if !context.settings()?.rename_sessions {
        return Err(Error::new(
            Code::Refused,
            format!(
                "the user has switched off sessions naming themselves; keep the name {}",
                caller.name
            ),
        ));
    }
    if caller.name_given {
        return Err(Error::new(
            Code::Refused,
            format!("the user named this session {}; keep the name", caller.name),
        ));
    }
    let label = crate::content::label_of(&asked.name)
        .ok_or_else(|| Error::new(Code::Invalid, "the name holds no letters or digits"))?;
    let terminal = caller
        .terminal
        .ok_or_else(|| Error::new(Code::Refused, "the session has no terminal yet"))?;
    let listed = context.daemon.sessions().await.map_err(Error::storage)?;
    let name = crate::starting::fresh_name(&label, &listed, Some(terminal));
    let held = listed
        .iter()
        .find(|s| s.id == terminal)
        .map(|s| tags::holding(&s.tags, crate::sessions::NAME))
        .unwrap_or_default();
    context
        .daemon
        .tag(terminal, tags::tagged(crate::sessions::NAME, &name), held)
        .await
        .map_err(Error::storage)?;
    let (id, kept) = (caller.id, name.clone());
    context
        .call(move |store| store.rename(id, &kept, false))
        .await?;
    answer(protocol::Renamed { name })
}

/// How long a session closing itself runs on once it is answered, for its
/// agent to take the answer in.
const CLOSING: Duration = Duration::from_secs(1);

/// End the caller's session as the user ends one, a moment after it is
/// answered: ending it at once would cut its agent off before the answer
/// reached it, and the agent would show the call as failed.
async fn close_own(context: &Context, caller: &Session) -> Result<Value> {
    let terminal = caller
        .terminal
        .ok_or_else(|| Error::new(Code::Refused, "the session has no terminal yet"))?;
    let (context, id) = (context.clone(), caller.id);
    crate::environment::spawn(async move {
        tokio::time::sleep(CLOSING).await;
        if let Err(error) = context.daemon.end(terminal).await {
            tracing::warn!(%id, %error, "cannot end a session that closed itself");
            return;
        }
        if let Err(error) = context.call(move |store| store.end(id)).await {
            tracing::warn!(
                %id,
                %error,
                "cannot record a session that closed itself as ended"
            );
        }
    });
    answer(protocol::Closing { closing: true })
}

/// End the caller's own session, or the one `asked` names, which the caller
/// opened.
pub(super) async fn close(
    context: &Context,
    caller: &Session,
    asked: protocol::CloseSession,
) -> Result<Value> {
    let Some(wanted) = asked.target.clone() else {
        return close_own(context, caller).await;
    };
    let caller_id = caller.id;
    let (record, allowed) = context
        .call(move |store| {
            let id = super::serve::addressed(store, &wanted)?;
            let record = store.known(id)?;
            let allowed = id == caller_id || store.owner_role(&record, caller_id)?.is_some();
            Ok((record, allowed))
        })
        .await?;
    if record.id == caller.id {
        return close_own(context, caller).await;
    }
    if !allowed {
        return Err(Error::new(
            Code::Refused,
            format!(
                "{} ({}) can only be closed by the session that opened it, its task requester or their successor Home Chat",
                record.name, record.code
            ),
        ));
    }
    let exited = record.rest == Some(tsumugi_model::Rest::Exited);
    if record.ended && !exited {
        return Err(Error::new(
            Code::Refused,
            format!("{} ({}) has ended already", record.name, record.code),
        ));
    }
    if !asked.force {
        let state = if exited {
            None
        } else {
            let terminal = record
                .terminal
                .ok_or_else(|| Error::new(Code::Refused, "the session has no terminal yet"))?;
            let listed = context.daemon.sessions().await.map_err(Error::storage)?;
            crate::sessions::agents(&listed)
                .find(|shown| crate::sessions::id_of(&shown.id) == Some(terminal))
                .map(|shown| shown.state)
        };
        // A directory that is no repository holds no changes to lose.
        let changes = tsumugi_vcs::git::changes(&record.cwd)
            .await
            .map_or(0, |changes| changes.len());
        let found = losses(state.as_ref(), changes);
        if !found.is_empty() {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "{} ({}) {}; call close_session again with force to end it anyway",
                    record.name,
                    record.code,
                    found.join(" and ")
                ),
            ));
        }
    }
    let (id, opener) = (record.id, caller.id);
    let note = format!(
        "[closed] {} ({}) closed this session.",
        caller.name, caller.code
    );
    // Its end is the opener's own, so the opener is not told of it as a
    // worker's failure.
    context.call(move |store| store.release_worker(id)).await?;
    let terminal = if exited {
        context.call(move |store| store.let_go(id)).await?;
        None
    } else {
        match record.terminal {
            Some(terminal) => Some(terminal),
            None => {
                let note = note.clone();
                context
                    .call(move |store| store.close_before_terminal(opener, id, &note))
                    .await?
            }
        }
    };
    if let Some(terminal) = terminal {
        context.daemon.end(terminal).await.map_err(Error::storage)?;
        context
            .call(move |store| {
                // A note both sessions list, which is how the user sees who ended
                // the session, beside the tree showing it ended.
                let note = store.send(opener, id, &note)?;
                store.delivered(note)?;
                store.end(id)
            })
            .await?;
    }
    answer(protocol::Closed {
        closed: record.id,
        code: record.code,
        name: record.name,
    })
}

/// What ending a session would lose, in words: work in hand, as it stands
/// in the tree, and changes its directory holds that no commit keeps.
fn losses(state: Option<&tsumugi_model::State>, changes: usize) -> Vec<String> {
    use tsumugi_model::State;
    let mut found = Vec::new();
    match state {
        Some(State::Working | State::Background) => found.push("is working".to_owned()),
        Some(State::Awaiting) => found.push("waits for a message".to_owned()),
        Some(State::Waiting(wait)) => found.push(format!("waits on the user ({wait})")),
        _ => {}
    }
    if changes > 0 {
        found.push(format!(
            "has {changes} uncommitted changes in its directory"
        ));
    }
    found
}

/// Tell the session that supervises the caller how its work ended.
pub(super) async fn report_done(
    context: &Context,
    caller: &Session,
    asked: protocol::ReportDone,
) -> Result<Value> {
    let (id, code) = (caller.id, caller.code.clone());
    let looking = context.settings()?.lessons.enabled;
    let (reported, lesson) = context
        .call(move |store| {
            let outcome = asked.outcome.word();
            // The leader of a run an event started reports to the user, and to
            // the session that had it tried again, if one did.
            let kept = store.report_run(
                id,
                asked.outcome == protocol::Outcome::Succeeded,
                &asked.summary,
                tsumugi_model::time::now_ms(),
            )?;
            let reported = match store.report_done(id, outcome, &asked.summary, &asked.files) {
                Err(error) if kept && error.code == Code::Refused => None,
                reported => Some(reported?),
            };
            // The report stands even if the timeline cannot be settled: it
            // cannot be made again.
            if let Err(error) = super::settling::settle(store, &code, outcome, &asked.summary) {
                tracing::warn!(%error, "cannot settle the timeline of a session that reported");
            }
            // A lesson is looked for only once the report stands.
            let lesson = match looking {
                true => crate::lessons::report_trigger(
                    store,
                    id,
                    &code,
                    outcome,
                    &asked.summary,
                    &asked.files,
                )
                .unwrap_or_else(|error| {
                    tracing::debug!(%error, "cannot tell whether a report holds a lesson");
                    None
                }),
                false => None,
            };
            Ok((reported, lesson))
        })
        .await?;
    if let Some(lesson) = lesson {
        crate::lessons::look(&context.watched, context.settings()?, lesson);
    }
    match reported {
        Some(reported) => answer(protocol::Reported { reported }),
        None => Ok(Value::String(
            "Kept for the user's Catch Up. End your turn now; the work host closes the session."
                .into(),
        )),
    }
}

/// Put the caller's question to the session above it, waking that session
/// when it sleeps.
pub(super) async fn ask_opener(
    context: &Context,
    caller: &Session,
    asked: protocol::AskOpener,
) -> Result<Value> {
    if asked.question.trim().is_empty() {
        return Err(Error::new(Code::Invalid, "the question is empty"));
    }
    if !context.settings()?.delegation.ask_opener {
        return Err(Error::new(
            Code::Refused,
            "the user has turned off asking the session above you; ask the user directly",
        ));
    }
    let id = caller.id;
    let above = context
        .call(move |store| store.question_recipient(id))
        .await?;
    // A session asleep is woken to take the question, which then goes to the
    // session that stands for it.
    let woken = match above.rest {
        Some(tsumugi_model::Rest::Hibernated) => Some(
            crate::restore::restart(above.id)
                .await
                .map_err(|why| {
                    Error::new(
                        Code::Refused,
                        format!(
                            "{} sleeps and could not be woken: {why}; ask the user directly",
                            above.name
                        ),
                    )
                })?
                .id,
        ),
        _ => None,
    };
    let (question, options) = (asked.question, asked.options);
    let (asked, to) = context
        .call(move |store| store.ask_opener(id, &question, &options, woken))
        .await?;
    answer(protocol::Asked {
        asked,
        to: to.code.to_string(),
        name: to.name,
    })
}

/// How long a session waits when it says nothing, and the longest it may.
const WAITING: Duration = Duration::from_secs(300);
const WAITING_AT_MOST: Duration = Duration::from_secs(3600);

fn waiting_limit(asked: Option<u64>) -> Duration {
    asked
        .map_or(WAITING, Duration::from_secs)
        .min(WAITING_AT_MOST)
}

const LOOKING: Duration = Duration::from_millis(200);

/// Take the oldest message waiting for the caller. Only hold the call open
/// for callers that use it to receive messages during a turn.
pub(super) async fn wait(
    context: &Context,
    caller: &Session,
    asked: protocol::Wait,
) -> Result<Value> {
    let wakes = matches!(
        caller.agent,
        Agent::Claude | Agent::Codex | Agent::Antigravity
    );
    let limit = if wakes {
        Duration::ZERO
    } else {
        waiting_limit(asked.timeout_seconds)
    };
    let until = tokio::time::Instant::now() + limit;
    let id = caller.id;
    let _held = (!wakes).then(|| crate::delegation::awaiting::hold(caller.terminal));
    loop {
        let taken = context
            .call(move |store| {
                let mut reply = None;
                store.take_fitting(id, 1, |message, sender| {
                    reply = Some(super::wait_reply(store, &message, sender.as_ref())?);
                    Ok(true)
                })?;
                Ok(reply)
            })
            .await?;
        if let Some(reply) = taken {
            return Ok(reply);
        }
        if tokio::time::Instant::now() >= until {
            let mut empty = answer(protocol::Waited {
                message: None,
                timed_out: true,
            })?;
            if wakes {
                empty["hint"] = Value::String(
                    "No message yet. End your turn: Tsumugi wakes you when one arrives.".into(),
                );
            }
            return Ok(empty);
        }
        tokio::time::sleep(LOOKING.min(until - tokio::time::Instant::now())).await;
    }
}

/// Ask the user the question a connector's proxy of the caller holds open,
/// and answer with the option picked, or none once the time is up. The
/// question stands only while this runs: the proxy closing its end drops
/// the request, and the question with it.
pub(super) async fn connector_approval(
    context: &Context,
    caller: &Session,
    asked: protocol::ConnectorApproval,
) -> Result<Value> {
    let mut question = asked.question;
    if question.options.is_empty() || question.options.len() > 9 {
        return Err(Error::new(
            Code::Invalid,
            "an approval offers one to nine choices",
        ));
    }
    question.multiple = false;
    question.allows_own = false;
    let Some(terminal) = caller.terminal else {
        return Err(Error::new(
            Code::Refused,
            "only a session in a terminal of Tsumugi can be asked",
        ));
    };
    let watched = context.watched.clone();
    let (held, answered) =
        crate::approvals::hold(&tsumugi_model::daemon::hex(terminal), question, move || {
            watched.relist()
        });
    let limit = Duration::from_secs(asked.timeout_seconds).min(WAITING_AT_MOST);
    let picked = tokio::time::timeout(limit, answered)
        .await
        .ok()
        .and_then(std::result::Result::ok);
    drop(held);
    answer(protocol::Approved { picked })
}

/// The bot the caller is a Home Chat of, and the connectors it has turned
/// on.
pub(super) async fn connector_scope(context: &Context, caller: &Session) -> Result<Value> {
    let caller = caller.clone();
    let (bot, running) = context
        .call(move |store| {
            Ok((
                store.bot_of_home_chat(&caller)?,
                store.bot_running(&caller)?,
            ))
        })
        .await?;
    let mcp_servers = running.map(|bot| bot.mcp_servers).unwrap_or_default();
    answer(match bot {
        Some(bot) => protocol::Scope {
            connectors: bot.connectors,
            bot: Some(bot.id),
            mcp_servers,
        },
        None => protocol::Scope {
            mcp_servers,
            ..Default::default()
        },
    })
}

/// Starts the supervised worker `start` in the task's `dir`, from the task's
/// `worker` launch unless it names an agent, profile, model or tier itself.
fn with_task_worker(
    start: &mut protocol::Start,
    dir: PathBuf,
    worker: &tsumugi_model::TryAs,
) -> Result<()> {
    start.dir = Some(dir);
    if start.agent.is_none()
        && start.profile.is_none()
        && start.model.is_none()
        && start.preset.is_none()
    {
        start.profile = crate::local_issues::profile_id(worker)
            .map_err(|error| Error::new(Code::Invalid, error))?;
        start.model = worker.model.clone();
        if start.effort.is_none() {
            start.effort = worker.effort.clone();
        }
    }
    Ok(())
}

/// `prompt`, told besides who supervises the session it starts.
fn supervised_prompt(prompt: &str, supervisor: &Session, consult_opener: bool) -> String {
    let mut told = format!(
        "{prompt}\n\n---\nYou are a worker supervised by the session {} ({}). \
         When your work is done, or you cannot go on, call the `report_done` tool once with the outcome \
         (succeeded or failed), a summary and the files you modified. \
         The user can read this session and step into it at any time.",
        supervisor.name, supervisor.code
    );
    if consult_opener {
        told.push_str(&format!(
            "\n\n{}",
            crate::delegation::launch::CONSULT_OPENER
        ));
    }
    told
}

/// The question with options the caller's agent is about to ask the user,
/// or has had answered, kept for the conversation the work host reads.
pub(super) fn asking(
    context: &Context,
    caller: &Session,
    asked: protocol::Asking,
) -> Result<Value> {
    let Some(terminal) = caller.terminal else {
        return Ok(Value::Null);
    };
    let session = tsumugi_model::daemon::hex(terminal);
    if asked.done {
        crate::asked::answered(&session, &asked.call);
    } else {
        crate::asked::ask(&session, &asked.call, asked.input);
    }
    context.watched.refresh_session_question(&session);
    Ok(Value::Null)
}

/// Note how the hook `asked` says the caller's agent stands, and have the
/// sessions listed again so that the tree and the supervisors hear of it now;
/// or, as its turn ends and is to go on, answer what it is told in place of
/// stopping, which is no end of a turn to tell of.
pub(super) async fn lifecycle(
    context: &Context,
    caller: &Session,
    asked: &protocol::Lifecycle,
) -> Result<Value> {
    if asked.event == "StopFailure" {
        let id = caller.id;
        let limited = asked.notification.as_deref() == Some("rate_limit");
        context.call(move |db| db.failed_usage(id, limited)).await?;
    }
    if asked.event == "Stop" {
        let stop = super::stopping::Stop {
            continued: asked.stop_hook_active,
            busy: false,
        };
        match super::stopping::hold(context, caller, stop).await {
            Ok(Some(note)) => return answer(protocol::Note { note: Some(note) }),
            Ok(None) => {}
            // A hold that cannot be made lets the agent stop.
            Err(error) => tracing::warn!(%error, "cannot hold a turn at its stop hook"),
        }
    }
    if matches!(
        asked.event.as_str(),
        "Stop" | "StopFailure" | "TurnSnapshot"
    ) && caller.terminal.is_some()
    {
        crate::turn_snapshots::stopped(&context.root, caller.id, &caller.cwd).await;
        if asked.event == "TurnSnapshot" {
            context.watched.relist();
        }
    }
    // Only Claude Code's dialog is answered from a phone, so only its request
    // is kept.
    if let (Some(permission), Some(terminal), tsumugi_model::Agent::Claude) =
        (&asked.permission, caller.terminal, caller.agent)
    {
        crate::permissions::tell(
            &tsumugi_model::daemon::hex(terminal),
            &permission.tool,
            &permission.input,
        );
    }
    if let Some(told) = crate::hooked::Told::of(&asked.event, asked.notification.as_deref()) {
        tells(context, caller, told);
    }
    Ok(Value::Null)
}

/// Note that the hook of the caller's agent told `told`, and have the sessions
/// listed again at once; nothing for a session with no terminal.
pub(super) fn tells(context: &Context, caller: &Session, told: crate::hooked::Told) {
    // A short turn can start and finish between two listings.
    if matches!(
        told,
        crate::hooked::Told::TurnEnded | crate::hooked::Told::Failed
    ) {
        crate::delegation::store::clear_consult(caller.id);
    }
    if let Some(terminal) = caller.terminal {
        crate::hooked::tell(&tsumugi_model::daemon::hex(terminal), told);
        context.watched.relist();
    }
}

/// The caller's agent goes on, by a prompt typed to it or a tool it uses: what
/// its hooks told of a stop or a dialog does not stand.
pub(super) fn goes_on(caller: &Session) {
    if let Some(terminal) = caller.terminal {
        crate::hooked::forget(&tsumugi_model::daemon::hex(terminal));
    }
}

/// What the caller's agent is told as a prompt arrives or once its
/// conversation was cleared: of its session's name, and, while nothing is on
/// its timeline, to record the plan of its work there. Nothing when neither
/// applies.
pub(super) async fn prompted(context: &Context, caller: &Session, cleared: bool) -> Result<Value> {
    let id = caller.id;
    context.call(move |db| db.usage_turn(id)).await?;
    super::mirroring::sync(context, caller).await;
    // A prompt typed answers or dismisses a question that was waiting.
    if let Some(terminal) = caller.terminal {
        crate::asked::forget(&tsumugi_model::daemon::hex(terminal));
        crate::permissions::forget(&tsumugi_model::daemon::hex(terminal));
        crate::hooked::forget(&tsumugi_model::daemon::hex(terminal));
    }
    context
        .holds
        .turn_began(caller.id, crate::delegation::now_ms());
    let naming = naming(context, caller, cleared).await?;
    let timeline = timeline_at_prompt(context, caller).await?;
    let note = match (naming, timeline) {
        (Some(naming), Some(timeline)) => Some(format!("{naming}\n\n{timeline}")),
        (naming, timeline) => naming.or(timeline),
    };
    answer(protocol::Note { note })
}

/// What the caller's agent is told as a prompt or a turn begins while
/// nothing is on its timeline: to record the plan of its work there. Nothing
/// once a task is, whether it recorded it or Tsumugi followed it.
pub(super) async fn timeline_at_prompt(
    context: &Context,
    caller: &Session,
) -> Result<Option<String>> {
    let code = caller.code.clone();
    let id = caller.id;
    let empty = context
        .call(move |store| super::stopping::needs_plan(store, id, &store.timeline_of(&code)?))
        .await?;
    Ok(empty.then(|| crate::delegation::launch::TIMELINE_AT_PROMPT.to_owned()))
}

/// What the caller's agent is told of its session's name: once its
/// conversation was cleared, that the name is of the work before, even one
/// a person gave, which a clear hands back to the agent; as each prompt
/// arrives, to weigh the name against the work. Nothing while renaming is
/// switched off, or at a prompt while a person's name stands.
async fn naming(context: &Context, caller: &Session, cleared: bool) -> Result<Option<String>> {
    if !context.settings()?.rename_sessions {
        return Ok(None);
    }
    if cleared {
        if caller.name_given {
            let id = caller.id;
            context.call(move |store| store.hand_back_name(id)).await?;
        }
        return Ok(Some(crate::delegation::launch::naming_after_clear(
            &caller.name,
        )));
    }
    Ok((!caller.name_given).then(|| crate::delegation::launch::naming_at_prompt(&caller.name)))
}

/// The ended session `wanted` names, by its code, its id or its
/// conversation, among `all`, whose conversation is to be resumed: the
/// newest record that fits. A conversation a running session holds is not
/// resumed a second time.
fn resumption(all: &[Session], wanted: &str) -> Result<Session> {
    let wanted = wanted.trim();
    let named = |session: &&Session| {
        session.id.to_string() == wanted
            || session.code.as_str() == wanted
            || session.conversation.as_deref() == Some(wanted)
    };
    let old = all.iter().rev().find(named).ok_or_else(|| {
        Error::new(
            Code::NotFound,
            format!("no session has the code, id or conversation {wanted}"),
        )
    })?;
    let conversation = old.conversation.as_deref().filter(|c| !c.is_empty());
    let held = all
        .iter()
        .find(|session| !session.ended && session.conversation.as_deref() == conversation)
        .filter(|_| conversation.is_some());
    if let Some(running) = held.or((!old.ended).then_some(old)) {
        return Err(Error::new(
            Code::Refused,
            format!(
                "{} ({}) runs this conversation; send to it instead of resuming it",
                running.name, running.code
            ),
        ));
    }
    if conversation.is_none() {
        return Err(Error::new(
            Code::Refused,
            format!("{} ({}) kept no conversation to resume", old.name, old.code),
        ));
    }
    Ok(old.clone())
}

/// The start that brings `old`'s conversation back as `name`: where, as
/// which agent and from which profile it ran, as it was started, and under
/// the same code.
fn resumed_request(old: &Session, name: String) -> crate::execution::StartRequest {
    crate::execution::StartRequest {
        agent: old.agent,
        profile: Some(old.profile.clone()),
        model: old.model.clone(),
        effort: old.effort.clone(),
        name,
        name_given: old.name_given,
        cwd: old.started_dir().to_path_buf(),
        permissions: old.permissions.clone(),
        resume: old.conversation.clone(),
        home: old.home.clone(),
        ..Default::default()
    }
}

/// `start` with the profile and model of the tier it names, from the user's
/// settings; a start that names no tier as it was. A tier that is not defined
/// fails, and so does one named beside what it stands in for, so nothing is
/// ever started as something other than what was asked.
pub(super) fn with_tier(
    settings: &crate::settings::Settings,
    mut start: protocol::Start,
) -> Result<protocol::Start> {
    let Some(tier) = start.preset.take() else {
        return Ok(start);
    };
    let chosen = [
        ("agent", start.agent.is_some()),
        ("profile", start.profile.is_some()),
        ("model", start.model.is_some()),
        ("resume", start.resume.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, given)| given.then_some(name))
    .collect::<Vec<_>>();
    if !chosen.is_empty() {
        return Err(Error::new(
            Code::Invalid,
            format!(
                "a preset chooses the agent, profile and model, and is no part of a resume; leave {} out, or leave the preset out",
                chosen.join(", ")
            ),
        ));
    }
    let named = settings
        .presets
        .iter()
        .find(|p| p.name == tier)
        .ok_or_else(|| {
            Error::new(
                Code::Invalid,
                format!("preset `{tier}` is not defined in [[presets]]"),
            )
        })?;
    if let Some(profile) = &named.profile
        && settings.find_profile(profile).is_none()
    {
        return Err(Error::new(
            Code::Invalid,
            format!(
                "preset `{}` names profile `{profile}`, which is not defined; the user fixes it under [[presets]] in settings.toml",
                tier
            ),
        ));
    }
    start.prompt = named.instructions(&start.prompt);
    start.profile = named.profile.clone();
    start.model = Some(named.model.clone()).filter(|model| !model.is_empty());
    if start.effort.is_none() {
        start.effort = Some(named.effort.clone()).filter(|effort| !effort.is_empty());
    }
    Ok(start)
}

/// `error` said as the tier it came from, when the start named one.
fn tiered_error(tier: Option<&str>, error: String) -> String {
    match tier {
        Some(tier) => format!("preset `{}`: {error}", tier),
        None => error,
    }
}

/// What a session working an issue is first told: the issue, then what its
/// opener adds.
fn issue_prompt(number: u64, issue: &tsumugi_model::LocalIssue, added: &str) -> String {
    let issue = format!("Local issue #{number}: {}\n\n{}", issue.title, issue.body);
    match added.trim() {
        "" => issue,
        added => format!("{issue}\n\n---\n{added}"),
    }
}

/// How a start a session asks for stands with the usage guard.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Pass {
    /// It is judged, and may be held.
    Judge,
    /// It was held and let go, from another profile when it was moved.
    Go(Option<Box<Moved>>),
}

pub(super) async fn start(
    context: &Context,
    caller: &Session,
    start: protocol::Start,
) -> Result<Value> {
    start_passing(context, caller, start, Pass::Judge).await
}

/// [`start`], as `pass` says of the usage guard.
pub(super) async fn start_passing(
    context: &Context,
    caller: &Session,
    mut start: protocol::Start,
    pass: Pass,
) -> Result<Value> {
    // Kept as it was asked for, to be made anew when it is held.
    let asked = start.clone();
    if let Some(issue) = &start.issue {
        check_issue(context, caller, issue).await?;
    }
    let prompt = start.prompt.trim().to_owned();
    if prompt.is_empty() && start.resume.is_none() && start.issue.is_none() {
        return Err(Error::new(Code::Invalid, "the prompt is empty"));
    }
    let settings = context.settings()?;
    if !settings.delegation.enabled {
        return Err(Error::new(
            Code::Refused,
            "the user has switched off sessions opening sessions; carry on yourself, or ask the user to open the session",
        ));
    }
    if let Some(limits) = start.limits {
        if !start.supervised || start.resume.is_some() {
            return Err(Error::new(
                Code::Invalid,
                "usage limits require a new supervised session",
            ));
        }
        if !limits.valid() {
            return Err(Error::new(
                Code::Invalid,
                "the cost limit must be finite and nonnegative",
            ));
        }
    }
    let bot = match start.bot.take() {
        Some(_) if start.resume.is_some() || !start.attempts.is_empty() => {
            return Err(Error::new(
                Code::Invalid,
                "a resume runs as the session ran, and each attempt as its own launch; leave bot out of both",
            ));
        }
        Some(selector) => {
            let bot = super::bots::named_for(context, caller, None, selector).await?;
            super::bots::as_bot(&mut start, &bot)?;
            Some(bot)
        }
        None => None,
    };
    if !start.attempts.is_empty() {
        return start_attempts(context, caller, &settings, start, asked, pass).await;
    }
    // A bot starts from its own launch, wherever the session works.
    if start.supervised && start.resume.is_none() && start.issue.is_none() && bot.is_none() {
        let leader = caller.id;
        if let Some((task_dir, worker)) = context
            .call(move |store| store.task_worker_launch(leader))
            .await?
            && let Ok(dir) =
                tsumugi_sys::fs::canonicalize(start.dir.as_deref().unwrap_or(&caller.cwd))
            && dir.starts_with(task_dir)
        {
            with_task_worker(&mut start, dir, &worker)?;
        }
    }
    let tier = start.preset.clone();
    let mut start = with_tier(&settings, start)?;
    let resumed = match &start.resume {
        Some(wanted) => {
            if start.dir.is_some()
                || start.worktree
                || start.base.is_some()
                || start.agent.is_some()
                || start.profile.is_some()
            {
                return Err(Error::new(
                    Code::Invalid,
                    "a resume runs where, as which agent and from which profile the session ran; leave dir, worktree, base, agent and profile out",
                ));
            }
            let wanted = wanted.clone();
            Some(
                context
                    .call(move |store| resumption(&store.sessions()?, &wanted))
                    .await?,
            )
        }
        None => None,
    };
    // A session that rests is brought back as restarting it does, in its
    // place, rather than started a second time.
    if let Some(old) = resumed.as_ref().filter(|old| old.rest.is_some()) {
        let woken = crate::restore::restart(old.id).await.map_err(|why| {
            Error::new(
                Code::Refused,
                format!("{} ({}) cannot be brought back: {why}", old.name, old.code),
            )
        })?;
        let (opener, id, supervised) = (caller.id, woken.id, start.supervised);
        context
            .call(move |store| {
                if supervised {
                    store.supervise(id)?;
                }
                if !prompt.is_empty() {
                    store.send(opener, id, &prompt)?;
                }
                Ok(())
            })
            .await?;
        return answer(protocol::Started {
            id: woken.id,
            code: woken.code,
            name: woken.name,
            dir: woken.cwd,
            usage_note: None,
        });
    }
    let worked = match &start.issue {
        Some(wanted) => {
            let wanted = wanted.clone();
            Some(
                context
                    .call(move |store| store.local_issue_named(&wanted))
                    .await?,
            )
        }
        None => None,
    };
    // The caller's own profile is not passed on: a session starts from the
    // one it names, else from the default; a resume from the one it ran from.
    let chosen = match &resumed {
        Some(old) => crate::programs::starting(&settings, Some(old.agent), Some(&old.profile)),
        None => crate::programs::starting(&settings, start.agent, start.profile.as_ref()),
    }
    .map_err(|error| Error::new(Code::Invalid, tiered_error(tier.as_deref(), error)))?;
    let (mut agent, mut profile) = (chosen.agent(), chosen.profile);
    if resumed.is_none() {
        let models = context.models.lock().expect("the models' lock");
        models
            .check(&profile, start.model.as_deref())
            .and_then(|()| {
                models.check_effort(&profile, start.model.as_deref(), start.effort.as_deref())
            })
            .map_err(|error| Error::new(Code::Invalid, tiered_error(tier.as_deref(), error)))?;
    }
    let dir = match (&resumed, &start.dir, &worked) {
        (Some(old), _, _) => old.cwd.clone(),
        (None, Some(dir), _) => dir.clone(),
        (None, None, Some((_, issue))) => issue.dir.clone(),
        (None, None, None) => caller.cwd.clone(),
    };
    let dir = tsumugi_sys::fs::canonicalize(&dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| Error::new(Code::Invalid, format!("{} is no directory", dir.display())))?;
    if start.base.is_some() && !start.worktree {
        return Err(Error::new(
            Code::Invalid,
            "a base revision needs a new worktree (worktree: true)",
        ));
    }
    let source = dir.clone();
    let named = worked.as_ref().map(|(_, issue)| issue.id.clone());
    context
        .call(move |store| store.check_start_dir(&source, named.as_deref()))
        .await?;
    // A conversation brought back belongs to the login it ran in, so it is
    // neither held nor moved.
    let moved = match pass {
        _ if resumed.is_some() => None,
        Pass::Go(moved) => moved.map(|m| *m),
        Pass::Judge => {
            let until = std::time::Instant::now() + crate::usage_guard::REQUEST_PATIENCE;
            match crate::usage_guard::settled(
                &context.watched,
                &context.root,
                &settings,
                (&profile, start.model.as_deref()),
                tier.as_deref(),
                |_| true,
                until,
            )
            .await
            {
                Verdict::Go | Verdict::Unread => None,
                Verdict::Move(moved) => Some(moved),
                Verdict::Hold {
                    short,
                    alternative,
                    standing,
                } => {
                    let name = match &worked {
                        Some((number, issue)) => format!("#{number} {}", issue.title),
                        None => held_name(&asked),
                    };
                    return hold(context, caller, name, asked, (short, alternative, standing))
                        .await;
                }
            }
        }
    };
    if let Some(moved) = &moved {
        let context = crate::programs::starting(&settings, None, Some(&moved.to.profile))
            .map_err(|error| Error::new(Code::Invalid, error))?;
        (agent, profile) = (context.agent(), context.profile);
        // They belong to the profile they were chosen for.
        let launch = moved.launch();
        (start.model, start.effort) = (launch.model, launch.effort);
    }
    // A session opened by a session waits for room, so the machine is not
    // loaded past what the user allows; the user's own starts are never held.
    let daemon = context.daemon.clone();
    crate::governor::wait_for_room(
        &limits_of(&settings),
        limits_of(&settings).patience,
        crate::governor::LOOK_EVERY,
        move || {
            let daemon = daemon.clone();
            async move {
                daemon
                    .sessions()
                    .await
                    .map(|listed| crate::governor::running(&listed))
                    .map_err(|error| error.to_string())
            }
        },
    )
    .await
    .map_err(|text| Error::new(Code::Refused, text))?;
    // Taken up before anything runs, so the issue holds its directory against
    // the queue from now on; a start that then fails marks it failed, as a
    // queued one does.
    let taken = match &worked {
        Some((_, issue)) => {
            let id = issue.id.clone();
            Some(
                context
                    .call(move |store| store.begin_issue_launch(id))
                    .await?,
            )
        }
        None => None,
    };
    let taken = taken.as_ref().map(|(issue, _guard)| issue);
    let launched = launch(
        context,
        caller,
        &settings,
        &start,
        resumed,
        (taken, bot.as_ref()),
        (agent, profile, dir),
    )
    .await;
    if let (Err(error), Some((_, issue))) = (&launched, taken) {
        let (id, message) = (issue.id.clone(), error.message.clone());
        if let Err(error) = context
            .call(move |store| store.fail_local_issue(&id, &message))
            .await
        {
            tracing::warn!(%error, "cannot mark an issue whose session did not start as failed");
        }
    }
    let started = launched?;
    let id = started.recorded.id;
    if let Some(tier) = tier
        && let Err(error) = context.call(move |db| db.record_tier(id, tier)).await
    {
        tracing::warn!(%error,"cannot record worker tier");
    }
    if let Some(moved) = &moved {
        crate::usage_guard::record_move(
            &context.watched,
            &context.root,
            &started.name,
            started.recorded.code.clone(),
            moved,
        )
        .await;
    }
    if start.supervised {
        // Recorded as soon as it has started: its agent needs longer than
        // that to make a first report.
        let worker = started.recorded.id;
        context.call(move |store| store.supervise(worker)).await?;
    }
    if start.resume.is_some() && agent != tsumugi_model::Agent::Claude && !prompt.is_empty() {
        let (opener, resumed) = (caller.id, started.recorded.id);
        context
            .call(move |store| store.send(opener, resumed, &prompt))
            .await?;
    }
    answer(protocol::Started {
        id: started.recorded.id,
        code: started.recorded.code,
        name: started.name,
        dir: started.dir,
        usage_note: joined_notes([
            moved.as_ref().map(Moved::says),
            usage_limits(&start, &settings).launch_note(),
        ]),
    })
}

fn joined_notes(notes: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    (!notes.is_empty()).then(|| notes.join("\n"))
}

/// What a start held before it was named is called.
fn held_name(start: &protocol::Start) -> String {
    crate::starting::name_for(start.name.as_deref(), &start.prompt, &[])
}

/// Hold the start `asked` that `caller` made, telling it so in place of the
/// session it asked for.
async fn hold(
    context: &Context,
    caller: &Session,
    name: String,
    asked: protocol::Start,
    (short, alternative, standing): (Shortage, Vec<Alternative>, Standing),
) -> Result<Value> {
    let why = short.says();
    let until = match standing {
        Standing::Paused => "until that limit resets",
        _ => "until the user chooses how it goes on, or that limit resets",
    };
    let held = Held {
        name: name.clone(),
        short,
        alternative,
        standing,
        start: Some(Box::new(asked)),
    };
    let opener = caller.id;
    context
        .call(move |store| store.hold_session(opener, &held))
        .await?;
    crate::usage_guard::publish(&context.watched, &context.root).await?;
    answer(protocol::StartHeld {
        held: true,
        note: format!(
            "“{name}” has not started: {why}. Tsumugi holds it {until}, then starts it by \
             itself and sends you a message with its code, or why it could not start. The user \
             has been told. Do not start it again or do its work yourself; go on with what does \
             not depend on it, or end your turn."
        ),
        name,
    })
}

/// Make the held starts of sessions that may go on now, each on its own, as
/// one may wait for room.
pub(super) async fn release_held(context: &Context) -> Result<()> {
    let rows = context
        .call(|store| {
            let mut rows = store.held_starts()?;
            rows.retain(|row| row.opener.is_some());
            Ok(rows)
        })
        .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let settings = context.settings()?;
    let mut review = crate::usage_guard::Review::new(&context.watched, &context.root, &settings);
    let mut changed = false;
    for row in rows {
        let (Some(opener), Some(start)) = (row.opener, row.held.start.clone()) else {
            continue;
        };
        let key = row.key;
        let Some(caller) = context
            .call(move |store| store.standing_opener(opener))
            .await?
        else {
            context
                .call(move |store| store.take_held_start(key))
                .await?;
            changed = true;
            continue;
        };
        let moved = match row.held.cleared() {
            Some(moved) => moved,
            None => {
                let short = &row.held.short;
                let model = short.model.as_deref().or(start.model.as_deref());
                let verdict = review
                    .verdict((&short.profile, model), start.preset.as_deref(), |_| true)
                    .await;
                let now = crate::delegation::now_ms();
                match crate::usage_guard::again(&row.held, &verdict, now) {
                    None | Some(Verdict::Unread) => continue,
                    Some(Verdict::Go) => None,
                    Some(Verdict::Move(moved)) => Some(moved),
                    Some(Verdict::Hold {
                        short,
                        alternative,
                        standing,
                    }) => {
                        let held = Held {
                            short,
                            alternative,
                            standing,
                            ..row.held
                        };
                        context
                            .call(move |store| store.replace_held_start(key, &held))
                            .await?;
                        changed = true;
                        continue;
                    }
                }
            }
        };
        // Taken out before it is made: a host that goes down meanwhile does
        // not make it twice.
        if !context
            .call(move |store| store.take_held_start(key))
            .await?
        {
            continue;
        }
        changed = true;
        let (context, name) = (context.clone(), row.held.name);
        crate::environment::spawn(async move {
            let made =
                start_passing(&context, &caller, *start, Pass::Go(moved.map(Box::new))).await;
            let told = match made {
                Ok(made) => {
                    format!("held_start_started\n“{name}” was held and has started: {made}")
                }
                Err(error) => format!(
                    "held_start_failed\n“{name}” was held and could not start: {}",
                    error.message
                ),
            };
            let caller = caller.id;
            if let Err(error) = context
                .call(move |store| store.notice(caller, &told).map(|_| ()))
                .await
            {
                tracing::warn!(%error, "cannot tell a session what became of its held start");
            }
        });
    }
    if changed {
        crate::usage_guard::publish(&context.watched, &context.root).await?;
    }
    Ok(())
}

/// Start the issue `start` names as the attempts it lists, each opened by
/// the caller.
async fn start_attempts(
    context: &Context,
    caller: &Session,
    settings: &crate::settings::Settings,
    mut start: protocol::Start,
    asked: protocol::Start,
    pass: Pass,
) -> Result<Value> {
    let Some(issue) = start.issue.clone() else {
        return Err(Error::new(
            Code::Invalid,
            "attempts try a local issue: name it with `issue`",
        ));
    };
    let beside: Vec<&str> = [
        ("dir", start.dir.is_some()),
        ("worktree", start.worktree),
        ("base", start.base.is_some()),
        ("agent", start.agent.is_some()),
        ("profile", start.profile.is_some()),
        ("model", start.model.is_some()),
        ("effort", start.effort.is_some()),
        ("tier", start.preset.is_some()),
        ("resume", start.resume.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, given)| given.then_some(name))
    .collect();
    if !beside.is_empty() {
        return Err(Error::new(
            Code::Invalid,
            format!(
                "each attempt starts in a worktree of its own from its own profile and model; leave {} out",
                beside.join(", ")
            ),
        ));
    }
    let mut moves = Vec::new();
    // One wait for them all, however many accounts they are of.
    let until = std::time::Instant::now() + crate::usage_guard::REQUEST_PATIENCE;
    for (at, tried) in start.attempts.iter_mut().enumerate() {
        let mut chosen = crate::attempts::context_of(settings, tried)
            .map_err(|error| Error::new(Code::Invalid, error))?;
        let moved = match &pass {
            Pass::Go(moved) => moved
                .as_deref()
                .cloned()
                .filter(|moved| moved.from.profile == chosen.profile),
            Pass::Judge => {
                match crate::usage_guard::settled(
                    &context.watched,
                    &context.root,
                    settings,
                    (&chosen.profile, tried.model.as_deref()),
                    None,
                    |_| true,
                    until,
                )
                .await
                {
                    Verdict::Go | Verdict::Unread => None,
                    Verdict::Move(moved) => Some(moved),
                    // One that is held holds them all, as they are compared.
                    Verdict::Hold {
                        short,
                        alternative,
                        standing,
                    } => {
                        let wanted = issue.clone();
                        let (number, issue) = context
                            .call(move |store| store.local_issue_named(&wanted))
                            .await?;
                        return hold(
                            context,
                            caller,
                            format!("#{number} {}", issue.title),
                            asked,
                            (short, alternative, standing),
                        )
                        .await;
                    }
                }
            }
        };
        if let Some(moved) = moved {
            *tried = moved.launch();
            chosen = crate::attempts::context_of(settings, tried)
                .map_err(|error| Error::new(Code::Invalid, error))?;
            moves.push((at, moved));
        }
        let models = context.models.lock().expect("the models' lock");
        models
            .check(&chosen.profile, tried.model.as_deref())
            .and_then(|()| {
                models.check_effort(
                    &chosen.profile,
                    tried.model.as_deref(),
                    tried.effort.as_deref(),
                )
            })
            .map_err(|error| Error::new(Code::Invalid, error))?;
    }
    let opener = crate::attempts::Opener {
        id: caller.id,
        supervised: start
            .supervised
            .then(|| supervised_prompt("", caller, settings.delegation.ask_opener)),
        show: !start.background,
        limits: usage_limits(&start, settings),
    };
    let usage_note = joined_notes(
        moves
            .iter()
            .map(|(_, moved)| Some(moved.says()))
            .chain([opener.limits.launch_note()]),
    );
    let host = crate::starting::Host {
        daemon: &context.daemon,
        root: &context.root,
        program: &context.program,
    };
    let (number, issue) =
        crate::attempts::start(host, settings, issue, start.attempts, Some(opener), None)
            .await
            .map_err(|error| Error::new(Code::Refused, error))?;
    for (at, moved) in &moves {
        let Some(id) = issue.attempts.get(*at).and_then(|attempt| attempt.record) else {
            continue;
        };
        let session = context.call(move |store| store.known(id)).await?;
        crate::usage_guard::record_move(
            &context.watched,
            &context.root,
            &session.name,
            session.code,
            moved,
        )
        .await;
    }
    let all = context.call(|store| store.numbered_local_issues()).await?;
    let mut result =
        serde_json::json!({"issue": crate::local_issues::summary_view(number, &issue, &all)});
    if let Some(note) = usage_note {
        result["usage_note"] = serde_json::Value::String(note);
    }
    answer(result)
}

/// Start the session `start` asks for, once what it asks was found fit.
async fn launch(
    context: &Context,
    caller: &Session,
    settings: &crate::settings::Settings,
    start: &protocol::Start,
    resumed: Option<Session>,
    (taken, bot): (
        Option<&(u64, tsumugi_model::LocalIssue)>,
        Option<&tsumugi_model::bot::Bot>,
    ),
    (agent, profile, dir): (
        tsumugi_model::Agent,
        tsumugi_model::profile::ProfileId,
        std::path::PathBuf,
    ),
) -> Result<crate::starting::Started> {
    let listed = context.daemon.sessions().await.map_err(Error::storage)?;
    let mut request = match &resumed {
        Some(old) => {
            let name = crate::starting::name_for(Some(&old.name), &old.name, &listed);
            let mut request = resumed_request(old, name);
            if old.agent == tsumugi_model::Agent::Claude {
                request.prompt = start.prompt.trim().to_owned();
            }
            request
        }
        None => {
            let prompt = start.prompt.trim();
            let prompt = match taken {
                Some((number, issue)) => issue_prompt(*number, issue, prompt),
                None => prompt.to_owned(),
            };
            crate::execution::StartRequest {
                limits: usage_limits(start, settings),
                agent,
                profile: Some(profile),
                model: start.model.clone(),
                effort: start.effort.clone(),
                name: crate::starting::name_for(start.name.as_deref(), &prompt, &listed),
                prompt: if start.supervised {
                    supervised_prompt(&prompt, caller, settings.delegation.ask_opener)
                } else {
                    prompt
                },
                permissions: start.permissions.clone().unwrap_or_default(),
                ..Default::default()
            }
        }
    };
    if let Some(bot) = bot {
        // Its home stays writable, so it keeps its memory; a read-only
        // session only where its agent's sandbox lets one directory be.
        let writes = request.permissions != tsumugi_model::AgentPermissions::ReadOnly
            || crate::bots::writes_home_read_only(agent);
        let persona =
            crate::bots::persona_with(bot, writes, Some(tsumugi_model::connector::taken_by(agent)))
                .await;
        request.run_as(bot, persona);
    }
    request.env = crate::daemon::agent_env();
    if let Ok(primary) = tsumugi_vcs::worktree::primary(&dir).await {
        request
            .env
            .extend(limits_of(settings).environment(&primary, &crate::governor::shared_root()));
    }
    request.started_ms = crate::delegation::now_ms();
    request.show = !start.background;
    request.local_issue = taken.map(|(_, issue)| issue.id.clone());
    let place = crate::starting::Place {
        dir,
        worktree: start.worktree,
        base: start.base.clone(),
    };
    let host = crate::starting::Host {
        daemon: &context.daemon,
        root: &context.root,
        program: &context.program,
    };
    crate::starting::start(host, settings, Some(caller.id), place, request)
        .await
        .map_err(|failure| {
            let code = match failure.stage {
                Stage::Refused => Code::Invalid,
                Stage::NotStarted | Stage::MayHaveRun | Stage::SetupFailed => Code::Storage,
            };
            Error::new(code, failure.message)
        })
}

fn usage_limits(
    start: &protocol::Start,
    settings: &crate::settings::Settings,
) -> crate::delegation::budget::Limits {
    if start.supervised && start.resume.is_none() {
        start
            .limits
            .unwrap_or_default()
            .resolve(&settings.delegation)
    } else {
        crate::delegation::budget::Limits::default()
    }
}

/// The limits the user's settings set.
fn limits_of(settings: &crate::settings::Settings) -> crate::governor::Limits {
    crate::governor::Limits::from(&settings.governor)
}

/// A directory the caller names, or its own, as an existing one on this work
/// machine.
fn directory(caller: &Session, named: Option<std::path::PathBuf>) -> Result<std::path::PathBuf> {
    let dir = match named {
        Some(dir) if dir.is_absolute() => dir,
        Some(dir) => caller.cwd.join(dir),
        None => caller.cwd.clone(),
    };
    tsumugi_sys::fs::canonicalize(&dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| Error::new(Code::Invalid, format!("{} is no directory", dir.display())))
}

/// Have the gate of the caller's repository run on its latest commit, and
/// answer once it ends or the patience asked for is up.
pub(super) async fn request_gate(
    context: &Context,
    caller: &Session,
    asked: protocol::RequestGate,
) -> Result<Value> {
    let dir = directory(caller, asked.dir)?;
    let settings = context.settings()?;
    crate::gate::ask(
        &context.daemon,
        &context.watched,
        Some(caller.id),
        settings,
        &dir,
        asked.wait_seconds,
    )
    .await
}

/// List the worktrees of the caller's repository that are done with, and
/// remove them when asked. Only a worktree with nothing to lose goes.
pub(super) async fn cleanup_worktrees(
    context: &Context,
    caller: &Session,
    asked: protocol::CleanupWorktrees,
) -> Result<Value> {
    let dir = directory(caller, asked.dir)?;
    crate::cleanup::ask(&context.daemon, context.settings()?, &dir, asked.remove).await
}

/// Merge the branch of a worktree into the main checkout, or read how that
/// stands, for the caller. What would conflict is answered, never begun.
pub(super) async fn merge_worktree(
    context: &Context,
    caller: &Session,
    asked: protocol::MergeWorktree,
) -> Result<Value> {
    let remove = asked.remove_after_merge();
    let asked = crate::worktree_cli::Asked {
        dir: asked.dir,
        branch: asked.branch,
        check: asked.check,
        changes: asked.changes,
        message: asked.message,
        close_issue: asked.close_issue,
        remove,
        resolve: asked.resolve,
    };
    if !asked.consistent() {
        return Err(Error::new(
            Code::Invalid,
            "a check reads only, and a resolve merges into the branch: leave changes, message, close_issue and remove out of both, and check out of a resolve",
        ));
    }
    let cwd = caller.cwd.clone();
    let (told, _) =
        crate::worktree_cli::carry_out(&context.root, &context.daemon, None, &asked, &cwd)
            .await
            .map_err(|error| Error::new(Code::Refused, error))?;
    Ok(told)
}

/// The ports the sessions and terminals of a worktree listen on: the caller's
/// own unless another is named, or every one's.
pub(super) async fn ports(caller: &Session, asked: protocol::Ports) -> Result<Value> {
    let dir = (!asked.all).then(|| match asked.worktree {
        Some(dir) if dir.is_absolute() => dir,
        Some(dir) => caller.cwd.join(dir),
        None => caller.cwd.clone(),
    });
    let listed = crate::ports::listed(dir)
        .await
        .map_err(|text| Error::new(Code::Storage, text))?;
    answer(listed)
}

/// The sessions that have not ended, narrowed as `filter` asks.
pub(super) async fn listed(all: Vec<Session>, filter: &protocol::Sessions) -> Result<Value> {
    let wanted_repo = match &filter.repo {
        Some(dir) => Some(tsumugi_vcs::common_dir(dir).await.ok_or_else(|| {
            Error::new(
                Code::Invalid,
                format!("{} is in no repository", dir.display()),
            )
        })?),
        None => None,
    };
    let wanted_dir = filter
        .dir
        .as_ref()
        .map(|dir| tsumugi_sys::fs::canonicalize(dir).unwrap_or(dir.clone()));
    let mut out = Vec::new();
    // A session asleep is listed, as it is woken by a message; one that ended
    // or exited is not.
    let asleep = |session: &Session| session.rest == Some(tsumugi_model::Rest::Hibernated);
    for session in all
        .iter()
        .filter(|session| !session.ended || asleep(session))
    {
        let repository = tsumugi_vcs::common_dir(&session.cwd).await;
        if wanted_repo.is_some() && repository != wanted_repo {
            continue;
        }
        if let Some(dir) = &wanted_dir
            && !session.cwd.starts_with(dir)
        {
            continue;
        }
        let opened_by = session
            .parent
            .and_then(|parent| all.iter().find(|s| s.id == parent))
            .map(protocol::Opener::of);
        out.push(protocol::Listed {
            id: session.id,
            code: session.code.clone(),
            name: session.name.clone(),
            agent: session.agent,
            dir: session.cwd.clone(),
            repository,
            readiness: session.readiness,
            opened_by,
            asleep: asleep(session),
        });
    }
    answer(out)
}

#[cfg(test)]
pub(super) mod tests;

pub(super) async fn usage_stats(context: &Context, filter: protocol::UsageStats) -> Result<Value> {
    let settings = crate::settings::current();
    let guard = settings.governor.usage_guard;
    let since = crate::delegation::store::history::since(filter.days.unwrap_or(14));
    let profiles = settings.profiles.clone();
    let readings = context.watched.usage_readings();
    context
        .call(move |db| {
            let mut results = Vec::new();
            for p in profiles.iter().filter(|p| {
                filter
                    .profile
                    .as_deref()
                    .is_none_or(|id| id == p.id.as_str())
            }) {
                let a = tsumugi_protocol::Account {
                    agent: p.agent(),
                    home: p.home.clone(),
                };
                let keep = guard.session_min_left_pct_for(p.agent());
                let mut report = db.usage_report(&a, since, keep)?;
                report.groups.retain(|g| g.profile == p.id.as_str());
                // Agents may count some models apart from the Session and Week limits.
                let others: Vec<_> = readings
                    .last(&a, std::time::Instant::now())
                    .into_iter()
                    .flatten()
                    .filter(|l| {
                        use tsumugi_model::usage::Window;
                        !matches!(l.window, Window::Session | Window::Week)
                    })
                    .map(|l| {
                        serde_json::json!({
                            "limit": tsumugi_protocol::window_name(&l.window),
                            "left": (100. - l.percent).clamp(0., 100.),
                            "resets_ms": l.resets_ms,
                        })
                    })
                    .collect();
                results.push(serde_json::json!({
                    "profile":p.id,
                    "agent":p.agent().key(),
                    "account_home":a.home,
                    "session_min_left_pct":keep,
                    "usage":report,
                    "other_limits":others
                }));
            }
            Ok(Value::Array(results))
        })
        .await
}
