//! Inbound DMs. Only the host holds the Slack connection and decides what leaves it.
use crate::delegation::{
    Code, Error, Result,
    app::{root, with_store},
    store::slack::*,
};
use crate::{connectors, watch::Watched};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};
use tokio::sync::{Mutex, Notify, watch};

mod transport;
use transport::*;
#[cfg(test)]
mod tests;

use tsumugi_protocol::{Answer, SlackChange, SlackStatus as Status};
pub(crate) use tsumugi_protocol::{SlackPending as Pending, SlackState as State};

pub(crate) async fn answer(
    w: &Watched,
    project: String,
    bot: String,
    change: Option<SlackChange>,
) -> std::result::Result<Answer, String> {
    let action = match change {
        None => Action::Status,
        Some(SlackChange::Connect {
            app_token,
            bot_token,
        }) => Action::Connect(
            Tokens::new(app_token.expose(), bot_token.expose())
                .map_err(|_| "Enter an xapp- app token and an xoxb- bot token.")?,
        ),
        Some(SlackChange::Remove) => Action::Remove,
        Some(SlackChange::Enabled(on)) => Action::Enabled(on),
        Some(SlackChange::Allow(id)) => Action::Allow(id),
        Some(SlackChange::Ignore(id)) => Action::Ignore(id),
        Some(SlackChange::Revoke(id)) => Action::Revoke(id),
        Some(SlackChange::AutoReply(on)) => Action::AutoReply(on),
    };
    apply(w, project, bot, action)
        .await
        .map(|state| Answer::BotSlack { state })
        .map_err(|e| e.message)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Status,
    Set(Tokens),
    Connect(Tokens),
    Remove,
    Enabled(bool),
    Allow(String),
    Ignore(String),
    Revoke(String),
    AutoReply(bool),
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Tokens {
    app: String,
    bot: String,
}
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens([redacted])")
    }
}
fn refused(reason: &str) -> Error {
    Error::new(Code::Refused, reason)
}
impl Tokens {
    pub(crate) fn parse(input: &str) -> Result<Self> {
        let mut lines = input.lines();
        let app = lines.next().unwrap_or_default();
        let bot = lines.next().unwrap_or_default();
        if lines.next().is_some() {
            return Err(refused("Supply only the app and bot tokens"));
        }
        Self::new(app, bot)
    }
    fn new(app: &str, bot: &str) -> Result<Self> {
        if !app.starts_with("xapp-")
            || !bot.starts_with("xoxb-")
            || [app, bot]
                .iter()
                .any(|s| s.len() <= 5 || s.len() > 4096 || !s.bytes().all(|c| c.is_ascii_graphic()))
        {
            return Err(refused(
                "Supply the app token and bot token on separate lines",
            ));
        }
        Ok(Self {
            app: app.into(),
            bot: bot.into(),
        })
    }
}

fn valid_id(s: &str, prefix: &str) -> bool {
    s.len() > prefix.len()
        && s.len() <= 64
        && s.starts_with(prefix)
        && s.bytes().all(|c| c.is_ascii_alphanumeric())
}
fn member(s: &str) -> bool {
    valid_id(s, "U") || valid_id(s, "W")
}
fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && s.chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\t'))
}

pub(crate) struct MessageData<'a> {
    pub id: &'a str,
    pub user: &'a str,
    pub channel: &'a str,
    pub thread: &'a str,
    pub text: &'a str,
}
fn message<'a>(v: &'a Value, team: &str, app: &str) -> Option<MessageData<'a>> {
    let p = &v["payload"];
    let e = &p["event"];
    let id = p["event_id"].as_str()?;
    let user = e["user"].as_str()?;
    let channel = e["channel"].as_str()?;
    let text = e["text"].as_str()?;
    let thread = e.get("thread_ts").unwrap_or(&e["ts"]).as_str()?;
    let (sec, frac) = thread.split_once('.')?;
    (v["type"] == "events_api"
        && p["type"] == "event_callback"
        && p["team_id"] == team
        && p["api_app_id"] == app
        && v.get("api_app_id").is_none_or(|a| a == app)
        && e["type"] == "message"
        && e["channel_type"] == "im"
        && ["subtype", "bot_id", "app_id"]
            .iter()
            .all(|k| e.get(k).is_none())
        && valid_id(id, "Ev")
        && member(user)
        && valid_id(channel, "D")
        && plain(text, super::MAX_MESSAGE - 256)
        && (1..=12).contains(&sec.len())
        && frac.len() == 6
        && sec.bytes().chain(frac.bytes()).all(|c| c.is_ascii_digit()))
    .then_some(MessageData {
        id,
        user,
        channel,
        thread,
        text,
    })
}

const KEY: &str = "slack-inbound";
const STORAGE_RETRY: Duration = Duration::from_secs(60);
/// A connection Slack ends sooner than this is not reopened at once.
const SETTLED: Duration = Duration::from_secs(10);
/// How long a DM waits for a Home Chat at work before its sender is told.
const PATIENCE_MS: i64 = 10 * 60 * 1000;
struct Worker {
    status: watch::Receiver<Status>,
    task: tokio::task::JoinHandle<()>,
}
#[derive(Default)]
pub(crate) struct Workers {
    running: Mutex<HashMap<String, Worker>>,
    pub(super) recent: super::external::RecentChats,
}

impl Workers {
    pub(crate) async fn stop(&self, id: &str) {
        let mut map = self.running.lock().await;
        stop(&mut map, id).await;
    }
}
async fn stop(map: &mut HashMap<String, Worker>, id: &str) {
    if let Some(old) = map.remove(id) {
        old.task.abort();
        let _ = old.task.await;
    }
}

async fn database<T: Send + 'static>(
    id: &str,
    f: impl FnOnce(&mut Connection, &str) -> Result<T> + Send + 'static,
) -> Result<T> {
    let id = id.to_owned();
    with_store(&root(), move |s| f(s.slack(), &id)).await
}

pub(crate) async fn apply(
    w: &Watched,
    project: String,
    bot: String,
    action: Action,
) -> Result<State> {
    if let Action::Allow(u) | Action::Ignore(u) | Action::Revoke(u) = &action
        && !member(u)
    {
        return Err(refused("Invalid Slack member id"));
    }
    super::editor_bot(project.clone(), bot.clone()).await?;
    let identity = if let Action::Set(tokens) | Action::Connect(tokens) = &action {
        Some(verify(tokens).await.map_err(|e| refused(e.reason()))?)
    } else {
        None
    };
    let mut map = w.slack.running.lock().await;
    let restart = matches!(
        action,
        Action::Enabled(_) | Action::Set(_) | Action::Connect(_) | Action::Remove
    );
    let mut result = database(&bot, move |db, b| {
        let tx = db.transaction()?;
        match &action {
            Action::Status => {}
            Action::Set(t) | Action::Connect(t) => {
                let (team, app, name) = identity.unwrap();
                register(&tx, b, &team, &app, &name)?;
                if matches!(action, Action::Connect(_)) {
                    change(&tx, b, &Action::Enabled(true))?;
                }
                let dir = connectors::root();
                let _lock = connectors::locked(&dir, b, KEY).map_err(Error::storage)?;
                connectors::save(&dir, b, KEY, &(team, app, t)).map_err(Error::storage)?;
            }
            Action::Remove => {
                let dir = connectors::root();
                let _lock = connectors::locked(&dir, b, KEY).map_err(Error::storage)?;
                if let Err(e) = std::fs::remove_file(connectors::file(&dir, b, KEY))
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(Error::storage(e));
                }
                change(&tx, b, &action)?;
            }
            _ => change(&tx, b, &action)?,
        }
        let s = state(&tx, b)?;
        tx.commit()?;
        Ok(s)
    })
    .await?;
    if restart {
        stop(&mut map, &bot).await;
        if result.enabled {
            launch(&mut map, w, project, bot.clone());
        }
    }
    if result.enabled {
        result.status = map.get(&bot).map_or(Status::Connecting, |worker| {
            let value = worker.status.borrow().clone();
            let stopped = worker.task.is_finished();
            result.retrying = !stopped && matches!(value, Status::Failed(_));
            if stopped && !matches!(value, Status::Failed(_)) {
                Status::Failed("Slack worker stopped".into())
            } else {
                value
            }
        });
    }
    Ok(result)
}

pub(crate) async fn start(w: &Watched) -> Result<()> {
    let mut map = w.slack.running.lock().await;
    let list = with_store(&root(), |s| {
        Ok(s.slack()
            .prepare("SELECT project,bot FROM bots JOIN slack_apps ON bots.id=bot WHERE enabled")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })
    .await?;
    for (project, bot) in list {
        if !map.contains_key(&bot) {
            launch(&mut map, w, project, bot);
        }
    }
    Ok(())
}

fn launch(map: &mut HashMap<String, Worker>, w: &Watched, project: String, bot: String) {
    let (tx, status) = watch::channel(Status::Connecting);
    let watched = w.clone();
    let id = bot.clone();
    let task = crate::environment::spawn(async move {
        while let Err(e) = run(&watched, &project, &id, &tx).await {
            tx.send_replace(Status::Failed(e.reason().into()));
            // Slack sends again what was not stored. A refusal stays refused.
            if !matches!(e, Failure::Storage) {
                break;
            }
            tokio::time::sleep(STORAGE_RETRY).await;
        }
    });
    map.insert(bot, Worker { task, status });
}

type Delivery<T> = std::result::Result<T, Failure>;
fn storage(_: Error) -> Failure {
    Failure::Storage
}

fn startup_failure(error: Error) -> Failure {
    match error.code {
        Code::Refused => Failure::Auth,
        _ => Failure::Storage,
    }
}

async fn run(w: &Watched, project: &str, b: &str, status: &watch::Sender<Status>) -> Delivery<()> {
    let (team, app, tokens) = database(b, |db, b| {
        recover(db, b)?;
        let (team, app): (String, String) = db.query_row(
            "SELECT team,app FROM slack_apps WHERE bot=? AND enabled",
            [b],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let dir = connectors::root();
        let _lock = connectors::locked(&dir, b, KEY).map_err(Error::storage)?;
        let bytes = std::fs::read(connectors::file(&dir, b, KEY)).map_err(Error::storage)?;
        let (saved_team, saved_app, tokens): (String, String, Tokens) =
            serde_json::from_slice(&bytes).map_err(|_| refused("Cannot read Slack credentials"))?;
        // A failed SQLite commit after replacing the credential file
        // must never route an old thread through a different installation.
        if saved_team != team || saved_app != app {
            return Err(refused("Slack installation changed"));
        }
        Ok((team, app, tokens))
    })
    .await
    .map_err(startup_failure)?;
    let wake = Notify::new();
    let names = Notify::new();
    tokio::select! {
        result = listen(b, &team, &app, &tokens, status, &wake, &names) => result,
        result = lookup_names(b, &tokens, &names) => result,
        result = deliver(w, project, b, &tokens, &wake) => result,
    }
}

async fn lookup_names(b: &str, t: &Tokens, wake: &Notify) -> Delivery<()> {
    loop {
        while let Ok(Some(member)) = database(b, |db, b| unnamed(db, b)).await {
            let name = display_name("https://slack.com/api/users.info", &t.bot, &member).await;
            if database(b, move |db, b| save_name(db, b, &member, &name))
                .await
                .is_err()
            {
                break;
            }
        }
        wake.notified().await;
    }
}

async fn listen(
    b: &str,
    team: &str,
    app: &str,
    t: &Tokens,
    status: &watch::Sender<Status>,
    wake: &Notify,
    names: &Notify,
) -> Delivery<()> {
    let mut delay = 1000;
    loop {
        status.send_replace(Status::Connecting);
        let started = tokio::time::Instant::now();
        let result = match open(t).await {
            Ok(ws) => {
                socket(ws, app, Duration::from_secs(60), WAIT, |v| async move {
                    if v["type"] == "hello" {
                        status.send_replace(Status::Connected);
                    } else if message(&v, team, app).is_some() {
                        let team = team.to_owned();
                        let app = app.to_owned();
                        database(b, move |db, b| {
                            receive(db, b, &message(&v, &team, &app).unwrap())
                        })
                        .await
                        .map_err(storage)?;
                        wake.notify_one();
                        names.notify_one();
                    }
                    Ok(())
                })
                .await
            }
            Err(e) => Err(e),
        };
        if started.elapsed() > Duration::from_secs(60) {
            delay = 1000;
        }
        match result {
            Ok(()) if started.elapsed() > SETTLED => continue,
            Ok(()) | Err(Failure::Retry) => {
                status.send_replace(Status::Failed(Failure::Retry.reason().into()));
                let jitter = std::collections::hash_map::RandomState::new();
                use std::hash::BuildHasher;
                tokio::time::sleep(Duration::from_millis(
                    delay / 2 + jitter.hash_one(b) % (delay / 2),
                ))
                .await;
                delay = (delay * 2).min(60000);
            }
            Err(e) => return Err(e),
        }
    }
}

async fn post(t: &Tokens, j: &Job, text: &str) -> Delivery<()> {
    api(
        POST,
        &t.bot,
        json!({
            "channel": j.channel, "thread_ts": j.thread, "text": text,
            "unfurl_links": false, "unfurl_media": false, "mrkdwn": false,
        }),
    )
    .await
    .map(drop)
}

fn reply_parts(answer: &str) -> Vec<String> {
    let normalized = answer.replace("\r\n", "\n").replace('\r', "\n");
    let mut rest = normalized.as_str();
    if !plain(rest, usize::MAX) {
        return Vec::new();
    }
    let mut parts = Vec::new();
    while rest.len() > 4000 {
        let prefix = &rest[..rest.floor_char_boundary(3900)];
        let end = prefix.rfind('\n').map_or(prefix.len(), |i| i + 1);
        let (part, tail) = rest.split_at(end);
        if !part.trim().is_empty() {
            parts.push(part.to_owned());
        }
        rest = tail;
    }
    if !rest.trim().is_empty() {
        parts.push(rest.to_owned());
    }
    parts
}

#[derive(Default)]
struct Pass {
    dispatched: bool,
    /// A DM is put off, and those after it wait behind it.
    deferred: bool,
    pending: bool,
}

impl Pass {
    fn can_dispatch(&mut self) -> bool {
        let held = self.dispatched || self.deferred;
        self.pending |= held;
        !held
    }

    fn defer(&mut self) {
        self.deferred = true;
        self.pending = true;
    }

    fn delivered(&mut self, automatic: bool) {
        self.dispatched = true;
        self.pending |= automatic;
    }
}

async fn deliver(w: &Watched, project: &str, b: &str, t: &Tokens, wake: &Notify) -> Delivery<()> {
    let mut silent = std::collections::HashSet::new();
    loop {
        let mut pass = Pass::default();
        for j in database(b, |db, b| jobs(db, b)).await.map_err(storage)? {
            let id = j.id.clone();
            if let Some(body) = &j.body {
                if !pass.can_dispatch() {
                    continue;
                }
                let patient = (tsumugi_model::time::now_ms() as i64) < j.created + PATIENCE_MS;
                if patient && super::external::occupied(w, project, b) {
                    pass.defer();
                    continue;
                }
                let Some(auto) = database(b, move |db, b| claim(db, b, &id, false))
                    .await
                    .map_err(storage)?
                else {
                    continue;
                };
                let text = tsumugi_model::conversation::incoming::slack(&j.user, body);
                let id = j.id.clone();
                let typing = async || match database(b, move |db, b| typing(db, b, &id)).await {
                    Ok(true) => Ok(()),
                    Ok(false) => Err("The message was withdrawn".into()),
                    Err(error) => Err(error.message),
                };
                let delivery =
                    super::external::prompt(w, project.into(), b.into(), &text, auto, typing).await;
                let busy = matches!(&delivery, Err(e) if e.starts_with("Answer the Home Chat")
                    || e.starts_with(super::external::NOT_READY));
                if busy && patient {
                    // Nothing was typed yet, so asking again repeats nothing.
                    let (id, body) = (j.id.clone(), body.clone());
                    database(b, move |db, b| requeue(db, b, &id, &body))
                        .await
                        .map_err(storage)?;
                    pass.defer();
                    continue;
                }
                let receipt = match &delivery {
                    Ok(_) if auto => {
                        "Tsumugi delivered your message. Its designated answer can be posted here."
                    }
                    Ok(_) => "Tsumugi delivered your message.",
                    Err(_) if busy => {
                        "Tsumugi did not deliver your message. The Home Chat is busy or waiting for an answer."
                    }
                    Err(_) => "Tsumugi could not confirm delivery of your message.",
                };
                if delivery.is_ok() {
                    pass.delivered(auto);
                }
                let result = delivery.ok().map(|d| (d.session, d.reference));
                let id = j.id.clone();
                if database(b, move |db, b| finish(db, b, &id, result))
                    .await
                    .map_err(storage)?
                    && matches!(post(t, &j, receipt).await, Err(Failure::Auth))
                {
                    return Err(Failure::Auth);
                }
            } else if let (Some(session), Some(reference)) = (&j.session, &j.reference) {
                use super::external::Draft;
                let parts = match super::external::automatic_draft(
                    w,
                    project.into(),
                    b.into(),
                    session,
                    reference.clone(),
                )
                .await
                {
                    Ok(Draft::Ready(answer)) => reply_parts(&answer),
                    Ok(Draft::Settled) => Vec::new(),
                    Ok(Draft::Pending) | Err(_) => {
                        pass.pending = true;
                        continue;
                    }
                };
                if parts.is_empty() {
                    // The state can lag the transcript, which then ends in
                    // what the bot said before its first tool.
                    if silent.insert(id.clone()) {
                        pass.pending = true;
                        continue;
                    }
                    silent.remove(&id);
                    database(b, move |db, b| settle(db, b, &id))
                        .await
                        .map_err(storage)?;
                    continue;
                }
                if database(b, move |db, b| claim(db, b, &id, true))
                    .await
                    .map_err(storage)?
                    != Some(true)
                {
                    continue;
                }
                // The store claims the entire answer. A partial post has no safe retry point.
                let mut sent = Ok(());
                for (index, part) in parts.into_iter().enumerate() {
                    if index > 0 {
                        let id = j.id.clone();
                        if !database(b, move |db, b| still_replying(db, b, &id))
                            .await
                            .map_err(storage)?
                        {
                            sent = Err(Failure::Retry);
                            break;
                        }
                    }
                    sent = post(t, &j, &part).await;
                    if sent.is_err() {
                        break;
                    }
                }
                let ok = sent.is_ok();
                let id = j.id;
                database(b, move |db, b| posted(db, b, &id, ok))
                    .await
                    .map_err(storage)?;
                if matches!(sent, Err(Failure::Auth)) {
                    return Err(Failure::Auth);
                }
            }
        }
        // A notification for a second DM can already be waiting while
        // the first turn has yet to appear in the watch tree.
        if pass.dispatched {
            tokio::time::sleep(Duration::from_secs(3)).await;
            continue;
        }
        tokio::select! {
            _ = wake.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(3)), if pass.pending => {}
        }
    }
}
