//! The work host owns issue processing independently of its connected windows.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tsumugi_model::profile::ProfileId;
use tsumugi_model::{
    Agent, LocalIssue, LocalIssueAction, NewLocalIssue, Session, SessionId, Set, TryAs,
};
use tsumugi_protocol::{Answer, TreeChange};

use crate::delegation::app::{root, with_store};
use crate::delegation::store::{Asker, Store};
use crate::delegation::{Code, Error, Result as DelegationResult};
use crate::settings::Settings;
use crate::watch::Watched;

pub(crate) mod pulls;

pub(crate) async fn create(watched: &Watched, issue: NewLocalIssue) -> Result<Answer, String> {
    let issue = prepare(issue).await?;
    edit(watched, IssueEditReply::Published, move |store| {
        store.add_local_issue(issue)
    })
    .await
}

pub(crate) async fn start_task(
    watched: &Watched,
    issue: NewLocalIssue,
    launch: TryAs,
    worker: TryAs,
) -> Result<Answer, String> {
    IssueQueue::local(watched)
        .start_task(issue, launch, worker)
        .await
        .map(|_| Answer::Done)
        .map_err(|e| e.to_string())
}

/// What a saved task is to start as.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TaskLaunch {
    pub leader: TryAs,
    pub worker: TryAs,
    pub bot: Option<String>,
}

/// What a caller names as `bot` to start a task led by no bot, though it
/// would be led by the bot whose Home Chat it is. A bot of that name is
/// named by its id.
pub(crate) const NO_BOT: &str = "none";

pub(crate) struct IssueQueue<'a> {
    watched: &'a Watched,
    root: PathBuf,
    settings: Settings,
    /// The session whose tool starts the task, which becomes its requester;
    /// none for the user, whatever window, command or phone they use.
    asker: Option<Asker>,
}

enum SavedStart {
    ProjectTask,
    Window { retry: bool },
}

impl<'a> IssueQueue<'a> {
    pub(crate) fn new(watched: &'a Watched, root: PathBuf, settings: Settings) -> Self {
        Self {
            watched,
            root,
            settings,
            asker: None,
        }
    }

    /// Start the task for the session `asker`, a requester of it.
    pub(crate) fn asked_by(mut self, asker: Asker) -> Self {
        self.asker = Some(asker);
        self
    }

    pub(crate) fn local(watched: &'a Watched) -> Self {
        Self::new(watched, root(), crate::settings::current())
    }

    pub(crate) async fn start_task(
        &self,
        mut issue: NewLocalIssue,
        launch: TryAs,
        worker: TryAs,
    ) -> DelegationResult<(u64, LocalIssue)> {
        let named = issue
            .project
            .take()
            .ok_or_else(|| invalid("Choose a project for the task"))?;
        let bot = issue.bot.take();
        let asker = self.asker.clone();
        let (project, bot) = with_store(&self.root, move |store| {
            let project = store.project_named(&named)?;
            let bot = match bot.as_deref() {
                Some(NO_BOT) => None,
                Some(name) => Some(store.bot_named(&project.id, name)?),
                None => home_bot(store, asker.as_ref(), &project.id)?,
            };
            Ok((project.id, bot))
        })
        .await?;
        let (launch, worker) = {
            let host = self.watched.host();
            let catalog = host.work().profile_models();
            (
                validate_leader(&self.settings, catalog, launch, true, bot.as_ref())?,
                validate_launch(&self.settings, catalog, worker, false).map_err(invalid)?,
            )
        };
        issue.bot = bot.map(|bot| bot.id);
        let issue = prepare_task(issue, project).map_err(invalid)?;
        let asker = self.asker.clone();
        let queued = with_store(&self.root, move |store| {
            let id = issue.id.clone();
            store.add_project_task(issue, launch, worker, asker.as_ref())?;
            store.local_issue_named(&id)
        })
        .await?;
        self.publish().await?;
        Ok(queued)
    }

    pub(crate) async fn start_saved_task(
        &self,
        selector: String,
        launch: TaskLaunch,
    ) -> DelegationResult<(u64, LocalIssue)> {
        self.start_saved_as(selector, launch, SavedStart::ProjectTask)
            .await
    }

    async fn start_saved_as(
        &self,
        selector: String,
        launch: TaskLaunch,
        mode: SavedStart,
    ) -> DelegationResult<(u64, LocalIssue)> {
        let settings = self.settings.clone();
        let catalog = self.watched.host().work().profile_models().to_vec();
        let asker = self.asker.clone();
        let queued = with_store(&self.root, move |store| {
            let (_, issue) = store.local_issue_named(&selector)?;
            let project = issue.project.as_deref();
            if matches!(mode, SavedStart::ProjectTask) && project.is_none() {
                return Err(invalid("Only a project task can be started this way"));
            }
            let retry = matches!(mode, SavedStart::Window { retry: true });
            let bot = match (project, launch.bot.as_deref()) {
                (Some(_), Some(NO_BOT)) => Set::Clear,
                (Some(project), Some(name)) => Set::To(store.bot_named(project, name)?),
                (Some(_), None) if matches!(mode, SavedStart::Window { retry: false }) => {
                    Set::Clear
                }
                // A bot saved with the task is kept; one that is none leaves
                // the task to the bot whose Home Chat asks for it.
                (Some(project), None) if issue.bot.is_none() => {
                    match home_bot(store, asker.as_ref(), project)? {
                        Some(bot) => Set::To(bot),
                        None => Set::Keep,
                    }
                }
                _ => Set::Keep,
            };
            let kept_bot = match (&bot, &launch.leader) {
                (Set::Keep, leader) if *leader == TryAs::default() => {
                    issue.bot.map(|id| store.bot(&id)).transpose()?
                }
                _ => None,
            };
            let leader_bot = match &bot {
                Set::To(bot) => Some(bot),
                _ => kept_bot.as_ref(),
            };
            let leader = validate_leader(
                &settings,
                &catalog,
                launch.leader,
                project.is_some(),
                leader_bot,
            )?;
            let worker =
                validate_launch(&settings, &catalog, launch.worker, false).map_err(invalid)?;
            let bot = match &bot {
                Set::To(bot) => Set::To(bot.id.as_str()),
                Set::Clear => Set::Clear,
                Set::Keep => Set::Keep,
            };
            store.start_local_issue_as(&issue.id, retry, leader, worker, bot, asker.as_ref())?;
            store.local_issue_named(&issue.id)
        })
        .await?;
        self.publish().await?;
        Ok(queued)
    }

    async fn publish(&self) -> DelegationResult<()> {
        publish_at(self.watched, &self.root).await?;
        self.watched.relist();
        Ok(())
    }
}

/// The bot whose Home Chat `asker` is, when it belongs to `project`: the bot
/// that leads a task it queues unless it names another or none.
fn home_bot(
    store: &Store,
    asker: Option<&Asker>,
    project: &str,
) -> DelegationResult<Option<tsumugi_model::bot::Bot>> {
    let Some(id) = asker.and_then(|asker| asker.bot.as_deref()) else {
        return Ok(None);
    };
    Ok(Some(store.bot(id)?).filter(|bot| bot.project == project))
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new(Code::Invalid, message)
}

fn validate_leader(
    settings: &Settings,
    catalog: &[tsumugi_model::ProfileModels],
    launch: TryAs,
    read_only: bool,
    bot: Option<&tsumugi_model::bot::Bot>,
) -> DelegationResult<TryAs> {
    if launch == TryAs::default() && bot.is_some() {
        // The launch stays on the bot so a queued task follows changes to it.
        validate_launch(settings, catalog, led_as(launch.clone(), bot), read_only)
            .map_err(invalid)?;
        return Ok(launch);
    }
    validate_launch(settings, catalog, launch, read_only).map_err(invalid)
}

fn validate_launch(
    settings: &Settings,
    catalog: &[tsumugi_model::ProfileModels],
    mut launch: TryAs,
    read_only: bool,
) -> Result<TryAs, String> {
    let default = launch == TryAs::default();
    if default && !read_only {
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
    if !default {
        launch.profile = Some(context.profile.to_string());
    }
    Ok(launch)
}

pub(crate) fn profile_id(launch: &TryAs) -> Result<Option<ProfileId>, String> {
    launch
        .profile
        .as_deref()
        .map(|name| name.parse::<ProfileId>().map_err(|e| e.to_string()))
        .transpose()
}

async fn prepare(issue: NewLocalIssue) -> Result<NewLocalIssue, String> {
    if let Some(selector) = issue.project.clone() {
        let project = with_store(&root(), move |store| store.project_named(&selector))
            .await
            .map_err(|e| e.to_string())?;
        return prepare_task(issue, project.id);
    }
    existing_directory(issue)
}

fn prepare_task(mut issue: NewLocalIssue, project: String) -> Result<NewLocalIssue, String> {
    if issue.id.parse::<SessionId>().is_err() {
        return Err("A task needs an id Tsumugi made".into());
    }
    let folder = crate::projects::task_folder(&project, &issue.id);
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
    issue.dir = folder;
    issue.project = Some(project);
    existing_directory(issue)
}

fn existing_directory(mut issue: NewLocalIssue) -> Result<NewLocalIssue, String> {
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
    edit(watched, IssueEditReply::Published, move |store| {
        store.start_local_issue(&id)
    })
    .await
}

pub(crate) async fn start_saved_as(
    watched: &Watched,
    id: String,
    retry: bool,
    launch: TryAs,
    worker: TryAs,
    bot: Option<String>,
) -> Result<Answer, String> {
    IssueQueue::local(watched)
        .start_saved_as(
            id,
            TaskLaunch {
                leader: launch,
                worker,
                bot,
            },
            SavedStart::Window { retry },
        )
        .await
        .map(|_| Answer::Done)
        .map_err(|e| e.to_string())
}

pub(crate) async fn change(watched: &Watched, id: String, retry: bool) -> Result<Answer, String> {
    edit(watched, IssueEditReply::Published, move |store| {
        if retry {
            store.retry_local_issue(&id)
        } else {
            store.cancel_local_issue(&id)
        }
    })
    .await
}

pub(crate) async fn close(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, IssueEditReply::Saved, move |store| {
        store.close_local_issue(&id)
    })
    .await
}

pub(crate) async fn done(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, IssueEditReply::Saved, move |store| {
        store.done_local_issue(&id)
    })
    .await
}

pub(crate) async fn reopen(watched: &Watched, id: String) -> Result<Answer, String> {
    edit(watched, IssueEditReply::Published, move |store| {
        store.reopen_local_issue(&id)
    })
    .await
}

pub(crate) async fn hide(watched: &Watched, id: String, hidden: bool) -> Result<Answer, String> {
    let reply = if hidden {
        IssueEditReply::Saved
    } else {
        IssueEditReply::Published
    };
    edit(watched, reply, move |store| {
        store.hide_local_issue(&id, hidden)
    })
    .await
}

pub(crate) async fn delete(watched: &Watched, id: String) -> Result<Answer, String> {
    let answer = edit(watched, IssueEditReply::Published, move |store| {
        store.delete_local_issue(&id)
    })
    .await?;
    // A deleted task's folder goes once nothing in it would be lost.
    crate::cleanup::folders::soon();
    Ok(answer)
}

pub(crate) async fn edit_saved(
    watched: &Watched,
    id: String,
    title: Option<String>,
    body: Option<String>,
) -> Result<Answer, String> {
    edit(watched, IssueEditReply::Published, move |store| {
        store.edit_local_issue(&id, title, body).map(|_| ())
    })
    .await
}

pub(crate) async fn order_saved(
    watched: &Watched,
    id: String,
    priority: Option<tsumugi_model::Priority>,
    after: Option<Vec<String>>,
    expected_after: Option<Vec<String>>,
) -> Result<Answer, String> {
    if priority.is_some() && after.is_none() && expected_after.is_none() {
        edit(watched, IssueEditReply::Saved, move |store| {
            store
                .apply_local_issue_order(&id, priority, after)
                .map(|_| ())
        })
        .await
    } else {
        edit(watched, IssueEditReply::Published, move |store| {
            store
                .set_checked_local_issue_order(&id, priority, after, expected_after)
                .map(|_| ())
        })
        .await
    }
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
    let mut view = issue_fields(number, issue, all);
    view["body"] = serde_json::json!(issue.body);
    view
}

pub(crate) fn summary_view(
    number: u64,
    issue: &LocalIssue,
    all: &[(u64, LocalIssue)],
) -> serde_json::Value {
    let mut view = issue_fields(number, issue, all);
    if let Some(fields) = view.as_object_mut() {
        fields.retain(|key, value| match key.as_str() {
            "hidden" => issue.hidden,
            "attempts" => !issue.attempts.is_empty(),
            _ => !value.is_null(),
        });
    }
    view
}

fn issue_fields(number: u64, issue: &LocalIssue, all: &[(u64, LocalIssue)]) -> serde_json::Value {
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
        "state": issue.state,
        "session": issue.session,
        "error": issue.error,
        "schedule": issue.schedule,
        "attempts": issue.attempts,
        "project": issue.project,
        "bot": issue.bot,
        "requester": issue.requester,
        "hidden": issue.hidden,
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

enum IssueEditReply {
    Saved,
    Published,
}

async fn edit(
    watched: &Watched,
    reply: IssueEditReply,
    change: impl FnOnce(&mut crate::delegation::store::Store) -> crate::delegation::Result<()>
    + Send
    + 'static,
) -> Result<Answer, String> {
    with_store(&root(), change)
        .await
        .map_err(|e| e.to_string())?;
    if let Err(error) = publish(watched).await {
        match reply {
            IssueEditReply::Saved => {
                tracing::warn!(%error, "cannot publish the issue list after saving a change")
            }
            IssueEditReply::Published => return Err(error),
        }
    }
    watched.relist();
    Ok(Answer::Done)
}

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    publish_at(watched, &root())
        .await
        .map_err(|e| e.to_string())
}

#[derive(Clone, Debug)]
pub(crate) struct Published {
    generation: Arc<()>,
    projects: PathBuf,
}

fn issue_changes(
    store: &Store,
    previous: Option<&Published>,
    read: impl FnOnce(&Store) -> DelegationResult<[TreeChange; 2]>,
) -> DelegationResult<Option<(Published, [TreeChange; 2])>> {
    // Sample before either read so a concurrent commit forces another look.
    let generation = store.publication_generation()?;
    let projects = crate::projects::projects_root();
    if previous
        .is_some_and(|last| Arc::ptr_eq(&generation, &last.generation) && projects == last.projects)
    {
        return Ok(None);
    }
    Ok(Some((
        Published {
            generation,
            projects,
        },
        read(store)?,
    )))
}

fn read_issues(store: &Store) -> DelegationResult<[TreeChange; 2]> {
    Ok([
        TreeChange::LocalIssues {
            issues: store.local_issues()?,
        },
        TreeChange::LinkedPulls {
            issues: store.linked_pulls()?,
        },
    ])
}

pub(crate) async fn publish_at(watched: &Watched, root: &Path) -> DelegationResult<()> {
    // Serialize the read through delivery so a slower reader cannot overwrite
    // a newer publication. The host itself stays unlocked during the read.
    let publications = watched.host().issue_publications.clone();
    let mut published = publications.lock().await;
    let previous = published.clone();
    if let Some((current, changes)) = with_store(root, move |store| {
        issue_changes(store, previous.as_ref(), read_issues)
    })
    .await?
    {
        watched.record(changes);
        *published = Some(current);
    }
    Ok(())
}

/// A successful listing reconciles old sessions before anything new is claimed.
/// The leader of each task a session queued is named its requester in
/// `sessions`, which the windows and the phone read from the listing.
pub(crate) async fn advance(
    watched: &Watched,
    sessions: &mut [Session],
    leaders: &mut crate::triggers::Quiet,
) -> Result<Vec<std::path::PathBuf>, String> {
    let listed = sessions.to_vec();
    // What the last look found: a leader's turn that ended stands its task as
    // waiting only once it was judged to wait for the user's reply.
    let replies = crate::replies::awaiting();
    let settings = crate::settings::current();
    let handoffs = pulls::check_ending(&root(), &settings.finish, &listed)
        .await
        .map_err(|error| error.to_string())?;
    let (before, after) = with_store(&root(), move |store| {
        let before = store.local_issue_records()?;
        store.follow_local_issues_finishing(&listed, Some(&replies), handoffs.as_ref())?;
        // A failure to tell a requester must not hold the queue back; it is
        // told on the next listing.
        if let Err(error) = store.tell_requesters() {
            tracing::warn!(%error, "cannot tell the requesters of tasks how they ended");
        }
        for (id, alias) in crate::cleanup::tasks::gone(&store.local_issue_records()?) {
            store.forget_task_member(&id, &alias)?;
        }
        let after = store.local_issue_records()?;
        Ok((before, after))
    })
    .await
    .map_err(|e| e.to_string())?;
    let cleared = crate::usage_guard::clear_queue(watched, &root(), &settings)
        .await
        .map_err(|error| error.to_string())?;
    let claimable = crate::usage_guard::claimable(&cleared);
    let claimed = with_store(&root(), move |store| store.claim_cleared_issues(&claimable))
        .await
        .map_err(|e| e.to_string())?;
    crate::cleanup::tasks::follow(&before, &after);
    crate::triggers::settle(leaders, watched, sessions).await;
    publish(watched).await?;
    for issue in claimed {
        let moved = cleared.get(&issue.id).and_then(Option::as_ref);
        match start(&issue, moved).await {
            Ok(started) => {
                if let Some(moved) = moved {
                    crate::usage_guard::record_move(
                        watched,
                        &root(),
                        &started.name,
                        started.recorded.code,
                        moved,
                    )
                    .await;
                }
            }
            Err(error) => {
                with_store(&root(), move |store| {
                    store.fail_local_issue(&issue.id, &error)
                })
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }
    crate::usage_guard::publish(watched, &root())
        .await
        .map_err(|error| error.to_string())?;
    publish(watched).await?;
    let issues = with_store(&root(), |store| store.local_issue_records())
        .await
        .map_err(|e| e.to_string())?;
    name_requesters(sessions, &issues);
    Ok(issues.iter().map(|issue| issue.dir.clone()).collect())
}

/// Names, on the session that leads each task of `issues` that a session
/// queued, who requested it and which session holds its reports.
fn name_requesters(sessions: &mut [Session], issues: &[LocalIssue]) {
    for session in sessions {
        session.requester = session.delegation.and_then(|record| {
            issues
                .iter()
                .find(|issue| issue.record == Some(record))
                .and_then(|issue| issue.requester.clone())
        });
    }
}

/// Start `issue`, from the profile it was `moved` to when it was.
async fn start(
    issue: &tsumugi_model::LocalIssue,
    moved: Option<&crate::usage_guard::Moved>,
) -> Result<crate::starting::Started, String> {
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
    let run = with_store(&root(), {
        let id = issue.id.clone();
        move |store| store.trigger_run(&id)
    })
    .await
    .map_err(|e| e.to_string())?;
    let bot = bot.map(|mut bot| {
        // Its persona tells of the connectors it has, and a run has none.
        if run.is_some() {
            bot.connectors.clear();
            bot.mcp_servers.clear();
        }
        bot
    });
    let launch = moved.map_or_else(
        || led_as(launch, bot.as_ref()),
        crate::usage_guard::Moved::launch,
    );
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
        Some((project, _)) if let Some(run) = &run => (
            crate::triggers::leader_prompt(project, issue, run, bot.as_ref()),
            tsumugi_model::AgentPermissions::ReadOnly,
        ),
        Some((project, resources)) => (
            crate::projects::leader_prompt(
                project,
                resources,
                issue,
                bot.as_ref(),
                settings.delegation.ask_opener,
                &settings.finish,
            ),
            tsumugi_model::AgentPermissions::ReadOnly,
        ),
        None => (
            format!("Local issue: {}\n\n{}", issue.title, issue.body),
            tsumugi_model::AgentPermissions::Default,
        ),
    };
    // A task started again after it was over may have had its folder taken
    // away with nothing in it to lose; it is made anew.
    if project.is_some() {
        std::fs::create_dir_all(&issue.dir)
            .map_err(|error| format!("cannot make {}: {error}", issue.dir.display()))?;
    }
    let agent = context.agent();
    let persona = match &bot {
        Some(bot) => {
            Some(crate::bots::persona(bot, crate::bots::writes_home_read_only(agent)).await)
        }
        None => None,
    };
    let limits = if project.is_some() {
        crate::delegation::budget::Limits::default().resolve(&settings.delegation)
    } else {
        Default::default()
    };
    let request = crate::execution::StartRequest {
        limits,
        local_issue: Some(issue.id.clone()),
        agent: context.agent(),
        profile: Some(context.profile),
        model: launch.model,
        effort: launch.effort,
        name,
        name_given: true,
        prompt,
        persona,
        writable: bot.iter().map(|bot| bot.home.clone()).collect(),
        connectors: bot.as_ref().and_then(crate::bots::connectors),
        mcp_servers: bot.iter().flat_map(|bot| bot.mcp_servers.clone()).collect(),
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
        .map_err(|failure| failure.message)
}

/// The launch a task's leader starts with: the one chosen for it, else the
/// profile and model of the bot it is led as.
pub(crate) fn led_as(launch: TryAs, bot: Option<&tsumugi_model::bot::Bot>) -> TryAs {
    match bot {
        Some(bot) if launch == TryAs::default() => TryAs {
            profile: bot.profile.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone(),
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
    fn unchanged_issue_publication_skips_copying_issues_and_reading_pulls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let id = SessionId::new().to_string();
        store
            .add_local_issue(NewLocalIssue {
                id: id.clone(),
                dir: dir.path().to_owned(),
                title: "One".into(),
                body: "Body".into(),
                project: None,
                priority: tsumugi_model::Priority::Normal,
                after: vec![],
                bot: None,
            })
            .unwrap();
        let (first, _) = issue_changes(&store, None, read_issues).unwrap().unwrap();
        assert!(
            issue_changes(&store, Some(&first), |_| panic!("read an unchanged list"))
                .unwrap()
                .is_none()
        );

        let other = rusqlite::Connection::open(&path).unwrap();
        other.execute(
            "INSERT INTO linked_pulls VALUES (?1, 'org/repo', 1, '/repo', 'topic', 'abc', 'PR', 'url', 'null', 0)",
            [&id],
        ).unwrap();
        let (second, [_, pulls]) = issue_changes(&store, Some(&first), |store| {
            let changes = read_issues(store)?;
            other.execute("UPDATE linked_pulls SET title = 'Updated'", [])?;
            Ok(changes)
        })
        .unwrap()
        .unwrap();
        assert!(matches!(pulls, TreeChange::LinkedPulls { issues } if issues[&id].len() == 1));
        let (third, [_, pulls]) = issue_changes(&store, Some(&second), read_issues)
            .unwrap()
            .unwrap();
        assert!(
            matches!(pulls, TreeChange::LinkedPulls { issues } if issues[&id][0].title == "Updated")
        );
        store.close_local_issue(&id).unwrap();
        let (_, [issues, _]) = issue_changes(&store, Some(&third), read_issues)
            .unwrap()
            .unwrap();
        assert!(
            matches!(issues, TreeChange::LocalIssues { issues } if issues[0].state == tsumugi_model::LocalIssueState::Closed)
        );
    }

    #[tokio::test]
    async fn bulk_issues_changes_are_confirmed_even_when_the_list_cannot_be_published() {
        use crate::environment::{Environment, run};
        use std::sync::{Arc, Mutex};
        use tsumugi_model::{LocalIssueState, Priority};

        let isolated = tempfile::tempdir().unwrap();
        let environment = Environment::at("bulk-issues", isolated.path()).unwrap();
        let issue_dir = isolated.path().to_owned();
        run(Some(environment), async {
            let watched = Watched::new(
                Arc::new(Mutex::new(crate::work::Host::default())),
                Arc::new(|_, _| {}),
            );
            let relists = watched.host().relist();
            let before = *relists.borrow();
            let [priority, hidden, closed, completed, ordinary] = with_store(&root(), move |store| {
                let mut save = |title: &str, after: Vec<String>| {
                    let id = SessionId::new().to_string();
                    store.add_local_issue(NewLocalIssue {
                        id: id.clone(),
                        dir: issue_dir.clone(),
                        title: title.into(),
                        body: String::new(),
                        project: None,
                        priority: Priority::Normal,
                        after,
                        bot: None,
                    })?;
                    Ok::<_, Error>(id)
                };
                let completed = save("Done", Vec::new())?;
                Ok([
                    save("Priority", vec![completed.clone()])?,
                    save("Hide", Vec::new())?,
                    save("Close", Vec::new())?,
                    completed,
                    save("Ordinary start", Vec::new())?,
                ])
            })
            .await
            .unwrap();
            let database = rusqlite::Connection::open(crate::delegation::app::database(&root()))
                .unwrap();
            database
                .execute(
                    "INSERT INTO linked_pulls
                     VALUES (?1, 'example/repo', 1, '/task', 'topic', 'commit', 'PR', 'url', 'invalid stage', 0)",
                    [&priority],
                )
                .unwrap();
            drop(database);
            assert!(publish(&watched).await.is_err());

            assert_eq!(
                order_saved(&watched, priority.clone(), Some(Priority::High), None, None).await,
                Ok(Answer::Done)
            );
            assert_eq!(hide(&watched, hidden.clone(), true).await, Ok(Answer::Done));
            assert_eq!(close(&watched, closed.clone()).await, Ok(Answer::Done));
            assert_eq!(done(&watched, completed.clone()).await, Ok(Answer::Done));
            assert!(done(&watched, completed.clone()).await.is_err());
            assert!(start_saved(&watched, ordinary.clone()).await.is_err());
            assert_eq!(*relists.borrow(), before + 4);

            with_store(&root(), move |store| {
                let ordered = store.local_issue_named(&priority)?.1;
                assert_eq!(ordered.priority, Priority::High);
                assert_eq!(ordered.after.as_slice(), std::slice::from_ref(&completed));
                assert!(store.local_issue_named(&hidden)?.1.hidden);
                assert_eq!(store.local_issue_named(&ordinary)?.1.state, LocalIssueState::Queued);
                assert_eq!(store.local_issue_named(&closed)?.1.state, LocalIssueState::Closed);
                assert_eq!(store.local_issue_named(&completed)?.1.state, LocalIssueState::Done);
                Ok(())
            })
            .await
            .unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn the_predecessors_of_an_issue_are_changed_through_the_ask_and_checked() {
        use crate::environment::{Environment, run};
        use std::sync::{Arc, Mutex};
        use tsumugi_model::Priority;

        let isolated = tempfile::tempdir().unwrap();
        let environment = Environment::at("issue-after", isolated.path()).unwrap();
        let issue_dir = isolated.path().to_owned();
        run(Some(environment), async {
            let watched = Watched::new(
                Arc::new(Mutex::new(crate::work::Host::default())),
                Arc::new(|_, _| {}),
            );
            let [a, b, c] = with_store(&root(), move |store| {
                let mut save = |title: &str, after: Vec<String>| {
                    let id = SessionId::new().to_string();
                    store.add_local_issue(NewLocalIssue {
                        id: id.clone(),
                        dir: issue_dir.clone(),
                        title: title.into(),
                        body: format!("{title} request"),
                        project: None,
                        priority: Priority::High,
                        after,
                        bot: None,
                    })?;
                    Ok::<_, Error>(id)
                };
                let a = save("a", Vec::new())?;
                let b = save("b", vec![a.clone()])?;
                Ok([a, b, save("c", Vec::new())?])
            })
            .await
            .unwrap();
            let read = |id: String| async move {
                with_store(&root(), move |store| Ok(store.local_issue_named(&id)?.1))
                    .await
                    .unwrap()
            };
            let order = |id: &str, after: Vec<&str>, expected: Option<Vec<&str>>| {
                let own = |l: Vec<&str>| l.into_iter().map(String::from).collect::<Vec<_>>();
                order_saved(
                    &watched,
                    id.into(),
                    None,
                    Some(own(after)),
                    expected.map(own),
                )
            };

            // Add, then take one of two away, as the details save them.
            assert_eq!(
                order(&c, vec![&a, &b], Some(vec![])).await,
                Ok(Answer::Done)
            );
            assert_eq!(read(c.clone()).await.after, [a.clone(), b.clone()]);
            assert_eq!(
                order(&c, vec![&b], Some(vec![&a, &b])).await,
                Ok(Answer::Done)
            );
            let saved = read(c.clone()).await;
            assert_eq!(saved.after, std::slice::from_ref(&b));
            assert_eq!(
                (saved.priority, saved.body.as_str()),
                (Priority::High, "c request")
            );

            // A stale list and a cycle are refused with why, and save nothing.
            let stale = order(&c, vec![], Some(vec![&a, &b])).await.unwrap_err();
            assert!(stale.contains("changed elsewhere"), "{stale}");
            let cycle = order(&a, vec![&c], None).await.unwrap_err();
            assert!(cycle.contains("already follows"), "{cycle}");
            assert_eq!(read(c.clone()).await.after, std::slice::from_ref(&b));
            assert!(read(a.clone()).await.after.is_empty());

            // An empty list frees it.
            assert_eq!(order(&c, vec![], None).await, Ok(Answer::Done));
            assert!(read(c).await.after.is_empty());
        })
        .await;
    }

    #[test]
    fn the_leader_of_a_task_a_session_queued_is_named_its_requester_and_no_other_session() {
        use tsumugi_model::{Requester, testing::session};
        let (leader, record) = (SessionId::new(), SessionId::new());
        let requester = Requester {
            session: SessionId::new(),
            bot: None,
            name: "Asker".into(),
            holder: None,
        };
        let task = |id: &str, record: Option<SessionId>, requester: Option<&Requester>| {
            let mut issue = LocalIssue {
                id: id.into(),
                record,
                requester: requester.cloned(),
                ..a_task()
            };
            issue.project = Some("p1".into());
            issue
        };
        let issues = [
            task("queued", Some(leader), Some(&requester)),
            task("users", Some(record), None),
        ];
        let mut sessions = [
            session("leader").delegation(leader).build(),
            session("users").delegation(record).build(),
            session("stray").build(),
        ];

        name_requesters(&mut sessions, &issues);

        assert_eq!(sessions[0].requester, Some(requester));
        assert_eq!(sessions[1].requester, None);
        assert_eq!(sessions[2].requester, None);
    }

    fn a_task() -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            id: "t".into(),
            number: 1,
            dir: "/tasks/t".into(),
            title: "t".into(),
            body: String::new(),
            state: tsumugi_model::LocalIssueState::Running,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            members: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn a_task_led_as_a_bot_starts_from_its_launch_unless_another_was_chosen() {
        let bot = tsumugi_model::bot::Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: None,
            profile: Some("claude".into()),
            model: Some("opus".into()),
            effort: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: Default::default(),
        };
        let chosen = TryAs {
            profile: Some("codex".into()),
            model: None,
            effort: None,
        };
        assert_eq!(
            led_as(TryAs::default(), Some(&bot)).model.as_deref(),
            Some("opus")
        );
        assert_eq!(led_as(chosen.clone(), Some(&bot)), chosen);
        assert_eq!(led_as(TryAs::default(), None), TryAs::default());
    }
}
