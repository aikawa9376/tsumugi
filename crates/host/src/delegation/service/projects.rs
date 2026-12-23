//! How every project stands, for a bot the user lets read it: counts and
//! titles, and nothing that opens or changes what they tell of.
use serde::Serialize;
use serde_json::Value;
use tsumugi_model::project::Project;
use tsumugi_model::{LocalIssue, LocalIssueState};
use tsumugi_protocol::TreeWork;

use super::Context;
use super::commands::tagged_bot;
use super::serve::answer;
use crate::delegation::store::Store;
use crate::delegation::{Code, Error, Result, Session};

/// The most titles given of a project's open or of its running tasks.
const TITLES: usize = 30;

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Summary {
    projects: Vec<ProjectSummary>,
}

/// All that is told of a project: a field added here is told to every bot
/// that may read the others.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct ProjectSummary {
    name: String,
    sessions: Sessions,
    tasks: Tasks,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Sessions {
    running: usize,
    /// Those of `running` that wait for the user.
    waiting: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Tasks {
    open: Titles,
    running: Titles,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Titles {
    count: usize,
    titles: Vec<String>,
}

impl Titles {
    fn of<'a>(tasks: impl Iterator<Item = &'a LocalIssue>) -> Self {
        let mut titles: Vec<String> = tasks.map(|task| task.title.clone()).collect();
        let count = titles.len();
        titles.truncate(TITLES);
        Self { count, titles }
    }
}

fn summarized(project: &Project, work: &TreeWork) -> ProjectSummary {
    let sessions: Vec<_> = work
        .sessions()
        .iter()
        .filter(|s| s.rest.is_none() && tsumugi_core::details::belongs(project, work, s))
        .collect();
    let replies = work.replies.as_ref();
    let tasks = |wanted: fn(LocalIssueState) -> bool| {
        Titles::of(work.local_issues.iter().filter(move |task| {
            task.project.as_ref() == Some(&project.id) && !task.hidden && wanted(task.state)
        }))
    };
    ProjectSummary {
        name: project.name.clone(),
        sessions: Sessions {
            running: sessions.len(),
            waiting: sessions
                .iter()
                .filter(|s| tsumugi_core::standing::of(s, replies).needs_you())
                .count(),
        },
        tasks: Tasks {
            open: tasks(|s| matches!(s, LocalIssueState::Open | LocalIssueState::Queued)),
            running: tasks(LocalIssueState::is_active),
        },
    }
}

fn summary_of(work: &TreeWork) -> Summary {
    Summary {
        projects: work
            .projects
            .iter()
            .filter(|project| !project.archived)
            .map(|project| summarized(project, work))
            .collect(),
    }
}

/// Whether `caller` runs as a bot that may read every project: the bot it is
/// `tagged` with, whose Home Chat it is or which leads the task it leads.
fn may_read(store: &Store, tagged: Option<&str>, caller: &Session) -> Result<bool> {
    if let Some(id) = tagged {
        return Ok(store.bot(id)?.cross_project_read);
    }
    if let Some(bot) = store.bot_of_home_chat(caller)? {
        return Ok(bot.cross_project_read);
    }
    let led = store
        .local_issues()?
        .into_iter()
        .find(|task| task.record == Some(caller.id))
        .and_then(|task| task.bot);
    led.map_or(Ok(false), |id| Ok(store.bot(&id)?.cross_project_read))
}

/// How every project stands. Whether the caller may read it is looked at on
/// each call, so the user's word holds for a session that runs already.
pub(super) async fn summary(context: &Context, caller: &Session) -> Result<Value> {
    let tagged = tagged_bot(context, caller);
    let caller = caller.clone();
    let mut work = crate::catch_up::tree_work(&context.watched);
    let root = crate::projects::projects_root();
    let work = context
        .call(move |store| {
            if !may_read(store, tagged.as_deref(), &caller)? {
                return Err(Error::new(
                    Code::Refused,
                    "Only a bot the user lets read all projects can ask for this. The user turns \
                     on \"Read all projects' progress\" in the bot's settings; tell them so if \
                     you need it",
                ));
            }
            work.projects = store.projects()?;
            for project in &mut work.projects {
                crate::bots::homed(project, &root);
            }
            work.local_issues = store.local_issues()?;
            Ok(work)
        })
        .await?;
    answer(summary_of(&work))
}

#[cfg(test)]
mod tests;
