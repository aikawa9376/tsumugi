//! What the work host answers an external MCP client: a program that is no
//! session and holds no credential, held to the grant it asked with.
use std::path::Path;

use serde_json::Value;

use super::{
    Context, bots, commands,
    serve::{answer, models_view},
};
use crate::delegation::{
    Code, Error, Result,
    protocol::{Command, Grant},
};

/// Where a client works, which it has not: a directory it leaves out or
/// gives relative to it must be named in full.
const NOWHERE: &str = "/";

/// `command` answered for a client held to `grant`, or refused.
pub(super) async fn dispatch(context: &Context, grant: Grant, command: Command) -> Result<Value> {
    let needed = command.client_grant().ok_or_else(|| {
        Error::new(
            Code::Refused,
            "An external MCP client cannot ask for that; Tsumugi offers it only to sessions",
        )
    })?;
    if needed > grant {
        return Err(Error::new(
            Code::Refused,
            format!(
                "This client was given {} access, and that needs {}; the user chooses it when \
                 they configure the client",
                word(grant),
                word(needed),
            ),
        ));
    }
    match command {
        Command::Context => answer(serde_json::json!({"client": grant})),
        Command::UsageStats(filter) => super::commands::usage_stats(context, filter).await,
        Command::Sessions(filter) => {
            let all = context.call(|store| store.sessions()).await?;
            commands::listed(all, &filter).await
        }
        Command::Models => models_view(context),
        Command::Projects => projects(context).await,
        Command::CatchUp => catch_up(context).await,
        Command::LocalIssues(asked) => {
            absolute(asked.dir.as_deref())?;
            commands::local_issues_in(context, Path::new(NOWHERE), None, asked).await
        }
        Command::ReadLocalIssue(asked) => commands::local_issue(context, None, asked).await,
        Command::Bots(asked) => bots::listing(context, None, asked).await,
        Command::Resources(asked) => {
            let Some(dir) = asked.dir.as_deref() else {
                return Err(nowhere("`dir`"));
            };
            absolute(Some(dir))?;
            commands::resources_in(context, Path::new(NOWHERE), asked).await
        }
        Command::CreateLocalIssue(mut asked) => {
            absolute(asked.dir.as_deref())?;
            if asked.project.is_none() && asked.dir.is_none() {
                return Err(nowhere("a `project` or `dir`"));
            }
            asked.body = format!("{FROM_A_CLIENT}\n\n{}", asked.body);
            commands::create_local_issue_in(context, Path::new(NOWHERE), None, asked).await
        }
        Command::BotChat(asked) => bots::bot_chat_as_client(context, asked).await,
        Command::StartLocalIssue(asked) => commands::queue_saved_task(context, None, asked).await,
        Command::StartTask(asked) => commands::queue_new_task(context, None, asked).await,
        // The list above is `client_grant`'s: a command it names is served.
        other => Err(Error::new(
            Code::Refused,
            format!("An external MCP client cannot ask for {other:?}"),
        )),
    }
}

/// What an issue an external client files begins with, so that whoever works
/// it reads that the request is not the user's own word.
const FROM_A_CLIENT: &str = "_Filed by an external MCP client._";

fn word(grant: Grant) -> &'static str {
    match grant {
        Grant::Read => "read-only",
        Grant::Write => "read and write",
        Grant::Start => "read, write and start",
    }
}

fn nowhere(what: &str) -> Error {
    Error::new(
        Code::Invalid,
        format!("An external client works in no directory: name {what}"),
    )
}

/// A directory a client names must be one on the work machine in full.
fn absolute(dir: Option<&Path>) -> Result<()> {
    match dir {
        Some(dir) if !dir.is_absolute() => Err(nowhere("an absolute path")),
        _ => Ok(()),
    }
}

/// The projects of the work host with their repositories on it.
async fn projects(context: &Context) -> Result<Value> {
    let listed = context.call(|store| store.projects()).await?;
    let projects: Vec<Value> = listed
        .into_iter()
        .map(|project| {
            let repositories: Vec<Value> = project
                .repositories
                .iter()
                .filter(|member| member.environment.is_none())
                .map(|member| serde_json::json!({"name": member.alias, "path": member.path}))
                .collect();
            serde_json::json!({
                "id": project.id,
                "name": project.name,
                "description": project.description,
                "archived": project.archived,
                "repositories": repositories,
            })
        })
        .collect();
    Ok(serde_json::json!({"projects": projects}))
}

/// What Catch Up shows now; nothing is marked as seen.
async fn catch_up(context: &Context) -> Result<Value> {
    let work = crate::catch_up::tree_work(&context.watched);
    let snapshot = context
        .call(move |store| store.read_catch_up(&work))
        .await?;
    answer(snapshot)
}

#[cfg(test)]
mod tests;
