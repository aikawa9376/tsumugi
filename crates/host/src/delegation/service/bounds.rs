//! What a session of a run that an event started may ask of the work host.
//!
//! The text such a run works on was written by others, so what it may do is
//! decided here and not left to what its agent was told.

use std::path::Path;

use tsumugi_model::{AgentPermissions, TriggerMode};

use super::Context;
use super::serve::addressed;
use crate::delegation::protocol::{self, Command};
use crate::delegation::store::Bound;
use crate::delegation::{Code, Error, Result, Session};

/// `command` as `caller` may have it done: as it is, for a session of no run;
/// narrowed to the run, or refused, for any other.
pub(super) async fn within(
    context: &Context,
    caller: &Session,
    command: Command,
) -> Result<Command> {
    if independent(&command) {
        return Ok(command);
    }
    let id = caller.id;
    let Some(bound) = context.call(move |store| store.run_of(id)).await? else {
        return Ok(command);
    };
    match command {
        Command::Send(send) => {
            let (to, issue) = (send.to.clone(), bound.issue.clone());
            let inside = context
                .call(move |store| {
                    let to = addressed(store, &to)?;
                    Ok(store.run_of(to)?.is_some_and(|of| of.issue == issue))
                })
                .await?;
            if inside {
                Ok(Command::Send(send))
            } else {
                Err(refused("writes only to the sessions of its own run"))
            }
        }
        Command::StartSession(start) => {
            let issue = bound.issue.clone();
            let folder = context
                .call(move |store| Ok(store.local_issue_named(&issue)?.1.dir))
                .await?;
            start_within(&bound, &folder, &caller.cwd, start).map(Command::StartSession)
        }
        other => allowed(&bound, caller.parent.is_some(), other),
    }
}

fn refused(why: &str) -> Error {
    Error::new(
        Code::Refused,
        format!(
            "This session belongs to a run that an event started by itself; it {why}. \
             Say in your report what you would have done, and the user decides"
        ),
    )
}

/// The session `start` asks for, writing nowhere but in the worktrees of the
/// run's own `folder`, and only in a run that drafts.
fn start_within(
    bound: &Bound,
    folder: &Path,
    cwd: &Path,
    mut start: protocol::Start,
) -> Result<protocol::Start> {
    if start.worktree
        || start.base.is_some()
        || start.resume.is_some()
        || start.issue.is_some()
        || start.bot.is_some()
        || !start.attempts.is_empty()
    {
        return Err(refused(
            "opens only new sessions in the run's own folder, without `worktree`, `base`, `resume`, `issue`, `bot` or `attempts`",
        ));
    }
    let canonical =
        |path: &Path| tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let inside = canonical(start.dir.as_deref().unwrap_or(cwd)).starts_with(canonical(folder));
    match start.permissions {
        None | Some(AgentPermissions::Default) if bound.mode == TriggerMode::DraftFix && inside => {
        }
        Some(AgentPermissions::Custom(_)) => {
            return Err(refused("chooses no permissions of its own"));
        }
        _ => start.permissions = Some(AgentPermissions::ReadOnly),
    }
    Ok(start)
}

fn independent(command: &Command) -> bool {
    match command {
        Command::ConnectorApproval(_) | Command::ConnectorScope => false,
        Command::Context
        | Command::LocalIssues(_)
        | Command::ReadLocalIssue(_)
        | Command::Resources(_)
        | Command::ObsidianVault(_)
        | Command::Bots(_)
        | Command::Sessions(_)
        | Command::UsageStats(_)
        | Command::Ports(_)
        | Command::PullRequestComments(_)
        | Command::Models
        | Command::ReadReview(_)
        | Command::Wait(_)
        | Command::Timeline => true,
        other => other.is_hook(),
    }
}

/// Every other command, named one by one so that a new one is refused until
/// someone decides about it.
fn allowed(bound: &Bound, opened: bool, command: Command) -> Result<Command> {
    match command {
        // A connector acts outside the machine, though its proxy asks as a
        // hook does.
        Command::ConnectorApproval(_) | Command::ConnectorScope => {
            Err(refused("has no connectors"))
        }
        free if independent(&free) => Ok(free),
        // These stay with the session, or reach the one above it.
        own @ (Command::TimelineTasks(_)
        | Command::Rename(_)
        | Command::Close(_)
        | Command::ReportDone(_)
        | Command::Wake(_)
        | Command::AwaitReply) => Ok(own),
        Command::AskOpener(asked) if opened => Ok(Command::AskOpener(asked)),
        Command::AskOpener(_) => Err(refused("was opened by no session it could ask")),
        Command::MergeWorktree(asked) if asked.check => Ok(Command::MergeWorktree(asked)),
        Command::MergeWorktree(_) => Err(refused("merges nothing")),
        Command::CleanupWorktrees(asked) if !asked.remove => Ok(Command::CleanupWorktrees(asked)),
        Command::WorktreeCheckpoint(asked) if !asked.acts_on_a_worktree() => {
            Ok(Command::WorktreeCheckpoint(asked))
        }
        Command::AddTaskRepository(mut asked) if bound.mode == TriggerMode::DraftFix => {
            // Its own task, whatever it names.
            asked.task = Some(bound.issue.clone());
            Ok(Command::AddTaskRepository(asked))
        }
        Command::AddTaskRepository(_) => Err(refused("only investigates and is given no worktree")),
        Command::OpenPullRequest(_) => Err(refused("publishes nothing")),
        // A gate runs the drafted code as the user, with the user's sign-ins.
        Command::RequestGate(_) => Err(refused(
            "has no gate run; have the tests run in the worktree instead",
        )),
        Command::Browser(_) => Err(refused("has no browser")),
        _ => Err(refused("changes nothing outside its own run")),
    }
}

#[cfg(test)]
#[path = "bounds_tests.rs"]
mod tests;
