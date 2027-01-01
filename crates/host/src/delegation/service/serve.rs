//! The delegation socket: each session's request read, its caller found and
//! its command handed on, and the answer written back.
use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};
use tsumugi_model::conversation::incoming;
use tsumugi_model::timeline::Timeline;
use tsumugi_model::{Agent, LocalIssueAction, SessionId};

use super::Context;
use super::commands::{
    ask_opener, close, listed, prompted, record_timeline, rename, report_done, start, wait,
};
use crate::delegation::{
    Code, Error, Message, Result, Session,
    protocol::{self, Command, Request, Response, VERSION},
    store::Store,
};

pub(super) async fn serve(listener: tsumugi_sys::local::Listener, context: Context) {
    let permits = Arc::new(tokio::sync::Semaphore::new(128));
    loop {
        let Ok(stream) = listener.accept().await else {
            break;
        };
        let Ok(permit) = permits.clone().try_acquire_owned() else {
            continue;
        };
        let context = context.clone();
        crate::environment::spawn(async move {
            let _permit = permit;
            let _ = reply(stream, context).await;
        });
    }
}

async fn reply(stream: tsumugi_sys::local::Stream, context: Context) -> Result<()> {
    let (read, mut write) = tokio::io::split(stream);
    let mut read = BufReader::new(read);
    let frame = protocol::read_frame(&mut read).await?;
    let result = match serde_json::from_slice::<Request>(&frame) {
        Ok(request) if request.version == VERSION => {
            // These hold the request open, so the caller going away ends them.
            if request.command.cancellable() {
                let Some(result) = until_disconnected(&mut read, dispatch(&context, request)).await
                else {
                    return Ok(());
                };
                result
            } else {
                dispatch(&context, request).await
            }
        }
        Ok(_) => {
            other_version(&context, &frame).await;
            Err(Error::new(Code::Invalid, protocol::OTHER_VERSION))
        }
        Err(error) => {
            other_version(&context, &frame).await;
            Err(Error::new(
                Code::Invalid,
                format!("invalid request: {error}"),
            ))
        }
    };
    protocol::write_frame(
        &mut write,
        &Response {
            version: VERSION,
            result,
        },
    )
    .await
}

/// What a request tells before it is read as one of this protocol's.
#[derive(serde::Deserialize)]
struct Peek {
    version: Option<u32>,
    credential: Option<String>,
}

/// Notes the session whose request spoke another protocol version than this
/// work host's, which keeps its agent from using Tsumugi's MCP tools: its
/// supervisor is told so when it stops without a report.
async fn other_version(context: &Context, frame: &[u8]) {
    let Ok(Peek {
        version,
        credential: Some(credential),
    }) = serde_json::from_slice(frame)
    else {
        return;
    };
    if version == Some(VERSION) {
        return;
    }
    if let Ok(id) = context
        .call(move |store| store.authenticate(&credential))
        .await
    {
        crate::delegation::reach::other_version(id);
    }
}

async fn until_disconnected<R, F>(read: &mut R, future: F) -> Option<Result<Value>>
where
    R: AsyncRead + Unpin,
    F: std::future::Future<Output = Result<Value>>,
{
    let mut byte = [0; 1];
    tokio::select! {
        biased;
        _ = read.read(&mut byte) => None,
        result = future => Some(result),
    }
}

async fn dispatch(context: &Context, request: Request) -> Result<Value> {
    // A client is no session: whatever credential it names is not looked at.
    if let Some(grant) = request.client {
        return super::client::dispatch(context, grant, request.command).await;
    }
    let credential = request.credential;
    if matches!(request.command, Command::Next) {
        return context
            .call(move |store| {
                let id = store.authenticate(&credential)?;
                if !store.has_waiting_message(id)? {
                    return Ok(Value::Null);
                }
                match next_message(store, id)? {
                    Some((message, sender)) => {
                        let reply = answer(delivery(store, &message, sender.as_ref())?)?;
                        check_size(&reply)?;
                        store.reserve(message.id);
                        Ok(reply)
                    }
                    None => Ok(Value::Null),
                }
            })
            .await;
    }
    let caller = context
        .call(move |store| {
            let id = store.authenticate(&credential)?;
            store.known(id)
        })
        .await?;
    if !request.command.is_hook() {
        crate::delegation::reach::reached(caller.id);
    }
    if request.command.acts() {
        from_own_conversation(&caller, request.thread.as_deref())?;
    }
    let command = super::bounds::within(context, &caller, request.command).await?;
    match command {
        Command::Context => {
            let parent = match caller.parent {
                Some(parent) => context.call(move |store| store.session(parent)).await?,
                None => None,
            };
            answer(protocol::Caller {
                id: caller.id,
                code: caller.code,
                name: caller.name,
                dir: caller.cwd,
                opened_by: parent.map(|p| protocol::Parent {
                    opener: protocol::Opener::of(&p),
                    ended: p.ended,
                }),
            })
        }
        Command::StartSession(start) => self::start(context, &caller, start).await,
        Command::CreateLocalIssue(issue) => {
            super::commands::create_local_issue(context, &caller, issue).await
        }
        Command::StartLocalIssue(asked) => {
            super::commands::start_local_issue(context, &caller, asked).await
        }
        Command::StartTask(asked) => super::commands::start_task(context, &caller, asked).await,
        Command::LocalIssues(asked) => super::commands::local_issues(context, &caller, asked).await,
        Command::ReadLocalIssue(asked) => {
            super::commands::local_issue(context, Some(&caller), asked).await
        }
        Command::CloseLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Close, asked)
                .await
        }
        Command::DoneLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Done, asked)
                .await
        }
        Command::ReopenLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Reopen, asked)
                .await
        }
        Command::HideLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Hide, asked)
                .await
        }
        Command::UnhideLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Unhide, asked)
                .await
        }
        Command::OrderLocalIssue(asked) => {
            super::commands::order_local_issue(context, &caller, asked).await
        }
        Command::CancelLocalIssue(asked) => {
            super::commands::change_local_issue(context, &caller, LocalIssueAction::Cancel, asked)
                .await
        }
        Command::ObsidianVault(asked) => super::commands::obsidian_vault(asked).await,
        Command::Resources(asked) => super::commands::resources(context, &caller, asked).await,
        Command::AddTaskRepository(asked) => {
            super::commands::add_task_repository(context, &caller, asked).await
        }
        Command::AddResource(asked) => super::commands::add_resource(context, &caller, asked).await,
        Command::Bots(asked) => super::bots::bots(context, &caller, asked).await,
        Command::ProjectsSummary => super::projects::summary(context, &caller).await,
        Command::BotChat(asked) => super::bots::bot_chat(context, &caller, asked).await,
        Command::BotTidy(asked) => super::bots::bot_tidy(context, &caller, asked).await,
        Command::ResetHomeChat => super::bots::reset_after_turn(context, &caller).await,
        Command::Wake(asked) => super::bots::wake_me(context, &caller, asked).await,
        Command::RemoveResource(asked) => super::commands::remove_resource(context, asked).await,
        Command::WorktreeCheckpoint(asked) => {
            super::commands::worktree_checkpoint(context, &caller, asked).await
        }
        Command::ReadReview(asked) => super::review::read(&caller, asked).await,
        Command::WriteReviewGuide(asked) => super::review::write_guide(&caller, asked).await,
        Command::Annotate(asked) => super::review::annotate(&caller, asked).await,
        Command::Writing(asked) => super::review::writing(&caller, asked).await,
        Command::Plan(told) => super::mirroring::follow(context, &caller, told).await,
        Command::Asking(asked) => super::commands::asking(context, &caller, asked),
        Command::Lifecycle(asked) => super::commands::lifecycle(context, &caller, &asked).await,
        Command::Rename(asked) => rename(context, &caller, asked).await,
        Command::Close(asked) => close(context, &caller, asked).await,
        Command::ReportDone(asked) => report_done(context, &caller, asked).await,
        Command::AskOpener(asked) => ask_opener(context, &caller, asked).await,
        Command::Wait(asked) => wait(context, &caller, asked).await,
        Command::ProjectSecrets => super::commands::project_secrets(context, &caller, None).await,
        Command::RunWithSecrets(args) => {
            super::commands::project_secrets(context, &caller, Some(args)).await
        }
        Command::ConnectorApproval(asked) => {
            super::commands::connector_approval(context, &caller, asked).await
        }
        Command::ConnectorScope => super::commands::connector_scope(context, &caller).await,
        Command::Prompted { cleared } => prompted(context, &caller, cleared).await,
        Command::Here { dir } => {
            // Told with each prompt and tool, so the agent has gone on.
            super::commands::goes_on(&caller);
            super::moves::here(context, &caller, dir).await
        }
        Command::TimelineTasks(asked) => record_timeline(context, &caller, asked).await,
        Command::AwaitReply => {
            // A supervisor whose workers still work waits on them, not on the
            // user: refused, the call does not mark the turn as waiting.
            let id = caller.id;
            if context
                .call(move |store| store.has_working_workers(id))
                .await?
            {
                return Err(Error::new(
                    Code::Refused,
                    "Your supervised workers are still at work. End your turn to receive their \
                     reports. Call await_reply only when you asked the user something in words.",
                ));
            }
            Ok(Value::String(
                "Noted: this turn waits for the user's reply. End your turn now.".into(),
            ))
        }
        Command::Timeline => {
            let code = caller.code.clone();
            let entries = context.call(move |store| store.timeline_of(&code)).await?;
            Ok(Value::String(Timeline::replay(&entries).text()))
        }
        Command::Send(send) => {
            let wanted = send.to.clone();
            let to = context
                .call(move |store| {
                    let to = addressed(store, &wanted)?;
                    store.known(to)
                })
                .await?;
            // A session asleep is woken to take the message, which then goes
            // to the session that stands for it.
            let to = match to.rest {
                Some(tsumugi_model::Rest::Hibernated) => {
                    crate::restore::restart(to.id)
                        .await
                        .map_err(|why| {
                            Error::new(
                                Code::Refused,
                                format!("{} sleeps and could not be woken: {why}", to.name),
                            )
                        })?
                        .id
                }
                _ => to.id,
            };
            let id = context
                .call(move |store| store.send(caller.id, to, &send.body))
                .await?;
            answer(protocol::Sent { sent: id })
        }
        Command::UsageStats(filter) => super::commands::usage_stats(context, filter).await,
        Command::Sessions(filter) => {
            let all = context.call(|store| store.sessions()).await?;
            listed(all, &filter).await
        }
        Command::Ports(asked) => super::commands::ports(&caller, asked).await,
        Command::PullRequestComments(asked) => {
            super::commands::pull_request_comments::read(context, &caller, asked).await
        }
        Command::OpenPullRequest(asked) => {
            super::commands::pull_request::open(context, &caller, asked).await
        }
        Command::RequestGate(asked) => super::commands::request_gate(context, &caller, asked).await,
        Command::CleanupWorktrees(asked) => {
            super::commands::cleanup_worktrees(context, &caller, asked).await
        }
        Command::MergeWorktree(asked) => {
            super::commands::merge_worktree(context, &caller, asked).await
        }
        Command::Browser(asked) => super::browsing::browser(context, &caller, asked).await,
        Command::Models => models_view(context),
        Command::Projects | Command::CatchUp => Err(Error::new(
            Code::Refused,
            "Only an external MCP client asks for that; a session reads it elsewhere",
        )),
        Command::Antigravity(asked) => super::antigravity::hook(context, &caller, asked).await,
        Command::Next => unreachable!("handled with authentication"),
        Command::Delivered { id } => {
            let recipient = caller.id;
            context
                .call(move |store| store.delivered_to(id, recipient))
                .await?;
            Ok(Value::Null)
        }
    }
}

/// A Codex session's own conversation acts for it; its subagents share its
/// tools but must go through it.
fn from_own_conversation(caller: &Session, thread: Option<&str>) -> Result<()> {
    match (caller.agent, &caller.conversation, thread) {
        (Agent::Codex, Some(own), Some(thread)) if own != thread => Err(Error::new(
            Code::Refused,
            "only the session's own conversation can act for it; subagents return their results to it",
        )),
        _ => Ok(()),
    }
}

/// The session `to` names, by its code or by the id of its record.
pub(super) fn addressed(store: &crate::delegation::store::Store, to: &str) -> Result<SessionId> {
    let found = match (
        to.parse::<SessionId>(),
        to.parse::<tsumugi_model::SessionCode>(),
    ) {
        (Ok(id), _) => store.session(id)?.map(|s| s.id),
        (_, Ok(code)) => store.by_code(&code)?.map(|s| s.id),
        _ => None,
    };
    found.ok_or_else(|| {
        Error::new(
            Code::NotFound,
            format!("no session has the code or id {to}"),
        )
    })
}

pub(super) fn reply_size(value: Value) -> Result<usize> {
    let response = Response {
        version: VERSION,
        result: Ok(value),
    };
    // read_frame counts the terminating newline too.
    Ok(serde_json::to_vec(&response).map_err(Error::storage)?.len() + 1)
}

fn check_size(value: &Value) -> Result<()> {
    if reply_size(value.clone())? > protocol::MAX_FRAME {
        return Err(Error::new(
            Code::Invalid,
            "the message is too large to deliver",
        ));
    }
    Ok(())
}

pub(in crate::delegation) fn wait_reply(
    store: &Store,
    message: &Message,
    sender: Option<&Session>,
) -> Result<Value> {
    let reply = answer(protocol::Waited {
        message: Some(delivery(store, message, sender)?),
        timed_out: false,
    })?;
    check_size(&reply)?;
    Ok(reply)
}

pub(super) fn delivery(
    store: &Store,
    message: &Message,
    sender: Option<&Session>,
) -> Result<protocol::Delivery> {
    use crate::delegation::store::Owner;
    let role = match sender {
        Some(from) => store.owner_role(&store.known(message.recipient)?, from.id)?,
        None => None,
    };
    let content = match role {
        Some(Owner::Successor) => labelled(message, sender, incoming::SUCCESSOR),
        Some(Owner::Requester) => labelled(message, sender, incoming::REQUESTER),
        _ => envelope(message, sender, role.and(message.sender)),
    };
    Ok(protocol::Delivery {
        id: message.id,
        from: message.sender,
        content,
    })
}

/// What a message reads as when it reaches its recipient's agent, which
/// `opener` is told to be the session that opened it, if any: a message from
/// that session is marked as one.
pub fn envelope(message: &Message, sender: Option<&Session>, opener: Option<SessionId>) -> String {
    let label = if sender.is_some_and(|s| Some(s.id) == opener) {
        incoming::OPENER
    } else {
        ""
    };
    labelled(message, sender, label)
}

fn labelled(message: &Message, sender: Option<&Session>, label: &str) -> String {
    match sender {
        Some(sender) => incoming::message(
            &sender.name,
            sender.code.as_str(),
            label,
            sender.cwd.display(),
            &message.body,
        ),
        None => match message.sender {
            Some(id) => incoming::anonymous(id, &message.body),
            None => incoming::schedule(&message.body),
        },
    }
}

/// The models each profile offers.
pub(super) fn models_view(context: &Context) -> Result<Value> {
    let settings = context.settings()?;
    let rows = context.models.lock().expect("the models' lock").view();
    let mut out = Vec::new();
    for row in rows {
        let presets: Vec<_> = settings
            .presets
            .iter()
            .filter(|p| p.profile.as_ref().unwrap_or(&settings.profile) == &row.profile)
            .map(|p| serde_json::json!({"name":p.name,"description":p.description}))
            .collect();
        let mut value = answer(row)?;
        if !presets.is_empty() {
            value["presets"] = Value::Array(presets);
        }
        out.push(value);
    }
    Ok(Value::Array(out))
}

/// `value` as the socket answers it.
pub(super) fn answer(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(Error::storage)
}

/// The oldest message waiting for `id`, and its sender.
pub(super) fn next_message(
    store: &Store,
    id: SessionId,
) -> Result<Option<(Message, Option<Session>)>> {
    let Some(message) = store.next_undelivered(id)? else {
        return Ok(None);
    };
    let sender = match message.sender {
        Some(sender) => store.session(sender)?,
        None => None,
    };
    Ok(Some((message, sender)))
}

#[tokio::test]
async fn empty_next_authenticates_without_loading_the_session_or_run() {
    let (_dir, context, _, _) = super::fixtures::conversation_watch("poll");
    let (id, token) = context
        .store
        .lock()
        .unwrap()
        .register(crate::delegation::store::NewSession {
            parent: None,
            agent: Agent::Claude,
            profile: tsumugi_model::profile::ProfileId::builtin(Agent::Claude),
            home: None,
            name: "poll".into(),
            cwd: "/repo".into(),
            launch: Default::default(),
            model: None,
            permissions: Default::default(),
            started_ms: 1,
            name_given: false,
            code: None,
        })
        .unwrap();
    let poll = |credential: &str| Request {
        version: VERSION,
        credential: credential.into(),
        command: Command::Next,
        client: None,
        thread: None,
    };
    let before = context.store.lock().unwrap().poll_reads();
    assert_eq!(
        dispatch(&context, poll("wrong")).await.unwrap_err().code,
        Code::Refused
    );
    assert_eq!(dispatch(&context, poll(&token)).await.unwrap(), Value::Null);
    assert_eq!(context.store.lock().unwrap().poll_reads(), before);
    let message = context.store.lock().unwrap().notice(id, "hello").unwrap();
    let first = dispatch(&context, poll(&token)).await.unwrap();
    assert_ne!(first, Value::Null);
    assert_eq!(dispatch(&context, poll(&token)).await.unwrap(), Value::Null);
    let caller = context.store.lock().unwrap().known(id).unwrap();
    assert!(
        super::stopping::waiting(&context, &caller)
            .await
            .unwrap()
            .is_none()
    );
    let waited = wait(
        &context,
        &caller,
        protocol::Wait {
            timeout_seconds: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(waited["timed_out"], true);
    context.store.lock().unwrap().delivered(message).unwrap();
    assert_eq!(dispatch(&context, poll(&token)).await.unwrap(), Value::Null);
}

#[cfg(test)]
mod tests;
