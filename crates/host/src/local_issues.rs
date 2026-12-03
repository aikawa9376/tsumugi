//! The work host owns issue processing independently of its connected windows.
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{
    Agent, LocalIssue, LocalIssueAction, NewLocalIssue, Session, SessionId, TryAs,
};
use tsumugi_protocol::{Answer, TreeChange};

use crate::delegation::app::{root, with_store};
use crate::watch::Watched;

pub(crate) async fn create(watched: &Watched, issue: NewLocalIssue) -> Result<Answer, String> {
    let issue = prepare(issue).await?;
    edit(watched, move |store| store.add_local_issue(issue)).await
}

pub(crate) async fn start_task(
    watched: &Watched,
    issue: NewLocalIssue,
    launch: TryAs,
    worker: TryAs,
) -> Result<Answer, String> {
    if issue.project.is_none() {
        return Err("Choose a project for the task".into());
    }
    let settings = crate::settings::current();
    let (launch, worker) = {
        let host = watched.host();
        let catalog = host.work().profile_models();
        (
            validate_launch(&settings, catalog, launch, true)?,
            validate_launch(&settings, catalog, worker, false)?,
        )
    };
    let issue = prepare(issue).await?;
    edit(watched, move |store| {
        store.add_project_task(issue, launch, worker)
    })
    .await
}

fn validate_launch(
    settings: &crate::settings::Settings,
    catalog: &[tsumugi_model::ProfileModels],
    mut launch: TryAs,
    read_only: bool,
) -> Result<TryAs, String> {
    if launch == TryAs::default() {
        return Ok(launch);
    }
    let profile = profile_id(&launch)?;
    let context = crate::programs::starting(settings, None, profile.as_ref())?;
    if read_only && context.agent() == Agent::Generic {
        return Err(
            "Choose an agent that supports read-only permissions for the task leader".into(),
        );
    }
    if let Some(model) = &mut launch.model {
        *model = model.trim().to_owned();
        if model.is_empty() {
            return Err("The model is empty".into());
        }
        if let Some(profile) = catalog
            .iter()
            .find(|p| p.profile == context.profile && p.agent == context.agent())
        {
            profile.check(model)?;
        }
    }
    // A chosen model belongs to one profile, even when the form showed Default.
    launch.profile = Some(context.profile.to_string());
    Ok(launch)
}

pub(crate) fn profile_id(launch: &TryAs) -> Result<Option<ProfileId>, String> {
    launch
        .profile
        .as_deref()
        .map(|name| name.parse::<ProfileId>().map_err(|e| e.to_string()))
        .transpose()
}

async fn prepare(mut issue: NewLocalIssue) -> Result<NewLocalIssue, String> {
    if let Some(selector) = issue.project.clone() {
        if issue.id.parse::<SessionId>().is_err() {
            return Err("A task needs an id Tsumugi made".into());
        }
        // A task is worked in the folder the work host keeps for it, never
        // in a directory the window names.
        let project = with_store(&root(), move |store| store.project_named(&selector))
            .await
            .map_err(|e| e.to_string())?;
        let folder = crate::projects::task_folder(&project.id, &issue.id);
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
        issue.dir = folder;
        issue.project = Some(project.id);
    }
    issue.dir = tsumugi_sys::fs::canonicalize(&issue.dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| "Choose an existing working directory on the work machine".to_owned())?;
    Ok(issue)
}

pub(crate) async fn queue(watched: &Watched, issue: NewLocalIssue) -> Result<Answer, String> {
    let id = issue.id.clone();
    create(watched, issue).await?;
    start_saved(watched, id).await
}

pub(crate) async fn start_saved(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, move |store| store.start_local_issue(&id)).await
}

pub(crate) async fn start_saved_as(
    watched: &Watched,
    id: String,
    retry: bool,
    launch: TryAs,
    worker: TryAs,
    bot: Option<String>,
) -> Result<Answer, String> {
    let project = with_store(&root(), {
        let id = id.clone();
        move |store| Ok(store.local_issue_named(&id)?.1.project.is_some())
    })
    .await
    .map_err(|e| e.to_string())?;
    let settings = crate::settings::current();
    let (launch, worker) = {
        let host = watched.host();
        let catalog = host.work().profile_models();
        (
            validate_launch(&settings, catalog, launch, project)?,
            validate_launch(&settings, catalog, worker, false)?,
        )
    };
    edit(watched, move |store| {
        if project && (!retry || bot.is_some()) {
            store.set_task_bot(&id, bot.as_deref())?;
        }
        store.start_local_issue_as(&id, retry, launch, worker)
    })
    .await
}

pub(crate) async fn change(watched: &Watched, id: String, retry: bool) -> Result<Answer, String> {
    edit(watched, move |store| {
        if retry {
            store.retry_local_issue(&id)
        } else {
            store.cancel_local_issue(&id)
        }
    })
    .await
}

pub(crate) async fn close(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, move |store| store.close_local_issue(&id)).await
}

pub(crate) async fn reopen(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, move |store| store.reopen_local_issue(&id)).await
}

pub(crate) async fn delete(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, move |store| store.delete_local_issue(&id)).await
}

pub(crate) async fn edit_saved(
    watched: &Watched,
    id: String,
    title: Option<String>,
    body: Option<String>,
) -> Result<Answer, String> {
    edit(watched, move |store| {
        store.edit_local_issue(&id, title, body).map(|_| ())
    })
    .await
}

pub(crate) async fn order_saved(
    watched: &Watched,
    id: String,
    priority: Option<tsumugi_model::Priority>,
    after: Option<Vec<String>>,
) -> Result<Answer, String> {
    edit(watched, move |store| {
        store
            .set_local_issue_order(&id, priority, after)
            .map(|_| ())
    })
    .await
}

pub(crate) async fn edit_named(
    watched: &Watched,
    selector: String,
    title: Option<String>,
    body: Option<String>,
) -> crate::delegation::Result<(u64, LocalIssue)> {
    let done = with_store(&root(), move |store| {
        store.edit_local_issue(&selector, title, body)
    })
    .await?;
    publish(watched)
        .await
        .map_err(crate::delegation::Error::storage)?;
    watched.relist();
    Ok(done)
}

/// Change the priority of the issue `selector` names, or the issues it
/// follows, which the windows then show.
pub(crate) async fn order_named(
    watched: &Watched,
    selector: String,
    priority: Option<tsumugi_model::Priority>,
    after: Option<Vec<String>>,
) -> crate::delegation::Result<(u64, LocalIssue)> {
    let done = with_store(&root(), move |store| {
        store.set_local_issue_order(&selector, priority, after)
    })
    .await?;
    publish(watched)
        .await
        .map_err(crate::delegation::Error::storage)?;
    watched.relist();
    Ok(done)
}

/// Do `action` to the issue `selector` names, which the windows then show.
pub(crate) async fn act(
    watched: &Watched,
    selector: &str,
    action: LocalIssueAction,
) -> crate::delegation::Result<(u64, LocalIssue)> {
    let selector = selector.to_owned();
    let done = with_store(&root(), move |store| {
        store.act_on_local_issue(&selector, action)
    })
    .await?;
    publish(watched)
        .await
        .map_err(crate::delegation::Error::storage)?;
    watched.relist();
    Ok(done)
}

/// The numbers of the issues of `all` among `ids`, in the order of `ids`.
fn numbers_of(
    ids: impl IntoIterator<Item = impl AsRef<str>>,
    all: &[(u64, LocalIssue)],
) -> Vec<u64> {
    ids.into_iter()
        .filter_map(|id| all.iter().find(|(_, i)| i.id == id.as_ref()))
        .map(|(number, _)| *number)
        .collect()
}

/// What an issue says of itself to a command or an agent, with the numbers
/// of the issues it follows and of those it still waits for, among `all`.
pub(crate) fn view(
    number: u64,
    issue: &LocalIssue,
    all: &[(u64, LocalIssue)],
) -> serde_json::Value {
    let unfinished = issue.after.iter().filter(|id| {
        all.iter()
            .any(|(_, i)| i.id == **id && !i.state.is_finished())
    });
    serde_json::json!({
        "priority": issue.priority,
        "after": numbers_of(&issue.after, all),
        "waiting_on": numbers_of(unfinished, all),
        "number": number,
        "id": issue.id,
        "dir": issue.dir,
        "title": issue.title,
        "body": issue.body,
        "state": issue.state,
        "session": issue.session,
        "error": issue.error,
        "schedule": issue.schedule,
        "attempts": issue.attempts,
        "project": issue.project,
    })
}

/// An attempt's profile and model as a command names them.
pub(crate) fn tried_as_word(tried: &TryAs) -> String {
    let profile = tried.profile.as_deref().unwrap_or("default profile");
    match &tried.model {
        Some(model) => format!("{profile}:{model}"),
        None => profile.to_owned(),
    }
}

async fn edit(
    watched: &Watched,
    change: impl FnOnce(&mut crate::delegation::store::Store) -> crate::delegation::Result<()>
    + Send
    + 'static,
) -> Result<Answer, String> {
    with_store(&root(), change)
        .await
        .map_err(|e| e.to_string())?;
    publish(watched).await?;
    watched.relist();
    Ok(Answer::Done)
}

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    let issues = with_store(&root(), |store| store.local_issues())
        .await
        .map_err(|e| e.to_string())?;
    watched.record([TreeChange::LocalIssues { issues }]);
    Ok(())
}

/// A successful listing reconciles old sessions before anything new is claimed.
pub(crate) async fn advance(
    watched: &Watched,
    sessions: &[Session],
) -> Result<Vec<std::path::PathBuf>, String> {
    let sessions = sessions.to_vec();
    let (before, after, claimed) = with_store(&root(), move |store| {
        let before = store.local_issues()?;
        store.follow_local_issues(&sessions)?;
        for (id, alias) in crate::cleanup::tasks::gone(&store.local_issues()?) {
            store.forget_task_member(&id, &alias)?;
        }
        let after = store.local_issues()?;
        Ok((before, after, store.claim_local_issues()?))
    })
    .await
    .map_err(|e| e.to_string())?;
    crate::cleanup::tasks::follow(&before, &after);
    publish(watched).await?;
    for issue in claimed {
        if let Err(error) = start(&issue).await {
            with_store(&root(), move |store| {
                store.fail_local_issue(&issue.id, &error)
            })
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    publish(watched).await?;
    with_store(&root(), |store| {
        Ok(store
            .local_issues()?
            .into_iter()
            .map(|issue| issue.dir)
            .collect())
    })
    .await
    .map_err(|e| e.to_string())
}

async fn start(issue: &tsumugi_model::LocalIssue) -> Result<(), String> {
    let settings = crate::settings::current();
    let launch = with_store(&root(), {
        let id = issue.id.clone();
        move |store| store.local_issue_launch(&id)
    })
    .await
    .map_err(|e| e.to_string())?;
    // A task led as a bot starts from the bot's profile and model unless
    // the user chose others for it.
    let bot = match &issue.bot {
        Some(id) => Some(
            crate::bots::known(id.clone())
                .await
                .map_err(|e| e.to_string())?,
        ),
        None => None,
    };
    let launch = led_as(launch, bot.as_ref());
    let profile = profile_id(&launch)?;
    let context = crate::programs::starting(&settings, None, profile.as_ref())?;
    let daemon = crate::daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let name = crate::starting::name_for(Some(&issue.title), &issue.body, &listed);
    // A task of a project is led from its folder by a session that only
    // reads, which has the work host make the worktrees its work is done in.
    let project = match issue.project.clone() {
        Some(id) => {
            let folder = crate::projects::projects_root().join(&id);
            Some(
                with_store(&root(), move |store| {
                    Ok((store.project(&id)?, store.resources(Some(&folder))?))
                })
                .await
                .map_err(|e| e.to_string())?,
            )
        }
        None => None,
    };
    let (prompt, permissions) = match &project {
        Some((project, resources)) => (
            crate::projects::leader_prompt(project, resources, issue, bot.as_ref()),
            tsumugi_model::AgentPermissions::ReadOnly,
        ),
        None => (
            format!("Local issue: {}\n\n{}", issue.title, issue.body),
            tsumugi_model::AgentPermissions::Default,
        ),
    };
    // A task's folder is new, and its leader would wait on Claude Code's
    // trust dialog before it reads the request.
    if project.is_some()
        && context.agent() == tsumugi_model::Agent::Claude
        && let Err(error) =
            tsumugi_agents::claude::places::trust(&context, &crate::paths::home(), &issue.dir)
    {
        tracing::warn!(%error, dir = %issue.dir.display(), "could not mark the task's folder trusted");
    }
    let agent = context.agent();
    let request = crate::execution::StartRequest {
        local_issue: Some(issue.id.clone()),
        agent: context.agent(),
        profile: Some(context.profile),
        model: launch.model,
        name,
        name_given: true,
        prompt,
        persona: bot
            .as_ref()
            .map(|bot| crate::bots::persona(bot, crate::bots::writes_home_read_only(agent))),
        writable: bot.iter().map(|bot| bot.home.clone()).collect(),
        permissions,
        env: crate::daemon::agent_env(),
        started_ms: tsumugi_model::time::now_ms(),
        ..Default::default()
    };
    let program = crate::work_host::tsumugi_program();
    let root = root();
    let host = crate::starting::Host {
        daemon: &daemon,
        root: &root,
        program: &program,
    };
    let place = crate::starting::Place {
        dir: issue.dir.clone(),
        worktree: false,
        base: None,
    };
    crate::starting::start(host, &settings, None, place, request)
        .await
        .map(|_| ())
        .map_err(|failure| failure.message)
}

/// The launch a task's leader starts with: the one chosen for it, else the
/// profile and model of the bot it is led as.
fn led_as(launch: TryAs, bot: Option<&tsumugi_model::bot::Bot>) -> TryAs {
    match bot {
        Some(bot) if launch == TryAs::default() => TryAs {
            profile: bot.profile.clone(),
            model: bot.model.clone(),
        },
        _ => launch,
    }
}

/// Start the issue `selector` names as one attempt for each of `tries`, as
/// the user asks from a window or the command line.
pub(crate) async fn try_as(
    watched: &Watched,
    selector: String,
    tries: Vec<TryAs>,
) -> Result<(u64, LocalIssue), String> {
    let settings = crate::settings::current();
    let (root, daemon, program) = (
        root(),
        crate::daemon::daemon(),
        crate::work_host::tsumugi_program(),
    );
    let host = crate::starting::Host {
        daemon: &daemon,
        root: &root,
        program: &program,
    };
    let started =
        crate::attempts::start(host, &settings, selector, tries, None, Some(watched)).await;
    watched.relist();
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_led_as_a_bot_starts_from_its_launch_unless_another_was_chosen() {
        let bot = tsumugi_model::bot::Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            profile: Some("claude".into()),
            model: Some("opus".into()),
            home: Default::default(),
        };
        let chosen = TryAs {
            profile: Some("codex".into()),
            model: None,
        };
        assert_eq!(
            led_as(TryAs::default(), Some(&bot)).model.as_deref(),
            Some("opus")
        );
        assert_eq!(led_as(chosen.clone(), Some(&bot)), chosen);
        assert_eq!(led_as(TryAs::default(), None), TryAs::default());
    }
}
