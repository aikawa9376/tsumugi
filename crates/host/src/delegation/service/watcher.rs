//! The watch kept on every recorded session: how it starts, whether it still
//! runs, the conversation it holds, and the messages handed over to Codex's
//! queue and to Antigravity's idle conversations.
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use tsumugi_model::{Agent, SessionId, StartupReadiness, State};
use tsumugi_term::tags;

use super::serve::{delivery, next_message};
use super::{Context, STALL};
use crate::delegation::{
    Error, Message, Readiness, Result, Session, launch::CLAUDE_CHANNEL, store::Store,
};
use crate::restore::Fate;
use crate::settings::RestoreSessions;

/// The tag a terminal carries once its warning about Tsumugi's channel was
/// confirmed, so that one launch is never confirmed twice.
const CHANNEL_CONFIRMED: &str = "tsumugi.channel-confirmed";

/// `told`, unless the terminal host is taking down what it tells ended.
/// The listing is read before it is asked, so whatever its stop ended is
/// already ended by the time it says it drains.
async fn judged(context: &Context, told: Fate) -> Fate {
    if told != Fate::Ended {
        return told;
    }
    crate::restore::settled(told, context.daemon.draining().await.ok())
}

pub(super) async fn supervise(context: Context) {
    let mut interval = tokio::time::interval(Duration::from_millis(500));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut watcher = Watcher::default();
    let mut last_error = None;
    loop {
        interval.tick().await;
        let result = watcher.tick(&context).await;
        if let Err(error) = super::commands::release_held(&context).await {
            tracing::warn!(%error, "cannot go on with the starts held for usage");
        }
        let error = result.err().map(|error| error.to_string());
        if let Some(error) = error.as_deref().filter(|_| error != last_error) {
            tracing::warn!(%error, "cannot watch sessions");
        }
        last_error = error;
    }
}

#[derive(Default)]
struct Watcher {
    /// Sessions a message is being handed to, one at a time each: Codex's
    /// through its queue, Antigravity's through its language server.
    delivering: HashSet<SessionId>,
    /// Each delivery ends with its session, and whether it failed.
    deliveries: tokio::task::JoinSet<(SessionId, bool)>,
    /// Antigravity sessions a message failed to reach, left alone until then.
    cooling: HashMap<SessionId, Instant>,
    /// Codex conversations being looked up from a shortened title.
    lookups: tokio::task::JoinSet<(SessionId, String, Option<String>)>,
    looking: HashSet<SessionId>,
    resolved: HashMap<SessionId, (String, String)>,
}

impl Watcher {
    async fn tick(&mut self, context: &Context) -> Result<()> {
        while let Some(done) = self.deliveries.try_join_next() {
            if let Ok((id, failed)) = done {
                self.delivering.remove(&id);
                if failed {
                    self.cooling.insert(id, Instant::now() + HANDING_OVER_AGAIN);
                }
            }
        }
        self.cooling.retain(|_, until| *until > Instant::now());
        while let Some(found) = self.lookups.try_join_next() {
            if let Ok((id, title, conversation)) = found {
                self.looking.remove(&id);
                if let Some(conversation) = conversation {
                    self.resolved.insert(id, (title, conversation));
                }
            }
        }
        let native = tokio::time::timeout(Duration::from_secs(3), context.daemon.sessions())
            .await
            .map_err(|_| Error::storage("the terminal daemon did not answer"))?
            .map_err(Error::storage)?;
        let now = context.daemon.generation();
        let mut interrupted = self.terminals(context, &native, now.as_deref()).await?;
        let antigravity = context.antigravity.clone();
        let records = context
            .call(move |store| {
                let records = store.watched_records()?;
                antigravity.discard_ended(&records);
                Ok(records)
            })
            .await?;
        for (record, terminal) in records
            .iter()
            .filter(|record| !record.ended)
            .filter_map(|record| Some((record, record.terminal?)))
        {
            let mut record = record.clone();
            let listed = native.iter().find(|native| native.id == terminal);
            if listed.is_none_or(|native| native.exited) {
                let id = record.id;
                let told = crate::restore::fate(
                    listed.map(|native| native.exited),
                    record.generation.as_deref(),
                    now.as_deref(),
                );
                match judged(context, told).await {
                    Fate::Interrupted => {
                        context.call(move |store| store.interrupt(id)).await?;
                        interrupted = true;
                    }
                    Fate::Ended if crate::restore::exited_on_its_own(listed.map(|n| n.exited)) => {
                        // What the program last wrote is why it left: the
                        // terminal host reports no exit code.
                        let screen = context.daemon.visible(terminal).await.unwrap_or_default();
                        let exit = tsumugi_model::Exit::seen(crate::delegation::now_ms(), &screen);
                        context
                            .call(move |store| store.exit(id, Some(exit)))
                            .await?;
                    }
                    Fate::Ended => context.call(move |store| store.end(id)).await?,
                    Fate::Runs | Fate::Unknown => {}
                }
                continue;
            }
            let native = listed.expect("a listed terminal that runs");
            if record.readiness != Readiness::Ready {
                let screen = context
                    .daemon
                    .visible(terminal)
                    .await
                    .map_err(Error::storage)?;
                self.starting(context, &record, native, &screen).await?;
            }
            if looked_up(record.agent) {
                let current = self
                    .follow_conversation(context, &mut record, native)
                    .await?;
                if record.agent == Agent::Codex && current && record.readiness == Readiness::Ready {
                    self.deliver(context, &record).await?;
                }
                if record.agent == Agent::Antigravity && record.readiness == Readiness::Ready {
                    self.hand_over(context, &record, terminal).await?;
                }
            } else {
                Self::learn_tagged_conversation(context, &mut record, native).await?;
            }
        }
        let restore = context
            .settings()
            .map_or(RestoreSessions::Ask, |settings| settings.restore_sessions);
        if interrupted && restore != RestoreSessions::Ask {
            let waiting = context
                .call(|store| {
                    Ok(crate::restore::listed(
                        &store.interrupted()?,
                        &store.interrupted_terminals()?,
                    ))
                })
                .await?;
            let chosen: Vec<String> = waiting.into_iter().map(|w| w.id).collect();
            tokio::spawn(async move {
                let done = match restore {
                    RestoreSessions::Always => crate::restore::bring_back(chosen).await.map(drop),
                    _ => crate::restore::let_go(chosen).await,
                };
                if let Err(error) = done {
                    tracing::warn!(%error, "cannot settle what the terminal host took with it");
                }
            });
        }
        Ok(())
    }

    /// Records the conversation the session's daemon session is tagged as
    /// holding, which the work host keeps there as it follows the agent.
    /// Codex's is followed from its title here instead, as delivering to it
    /// needs the conversation the moment its title names one.
    async fn learn_tagged_conversation(
        context: &Context,
        record: &mut Session,
        native: &tsumugi_term::Session,
    ) -> Result<()> {
        let Some(conversation) = crate::sessions::conversation_of(native) else {
            return Ok(());
        };
        if record.conversation.as_deref() == Some(conversation.as_str()) {
            return Ok(());
        }
        let (id, learned) = (record.id, conversation.clone());
        context
            .call(move |store| store.learn_conversation(id, &learned))
            .await?;
        record.conversation = Some(conversation);
        Ok(())
    }

    /// Records each terminal the terminal host no longer holds as ended, or
    /// as interrupted when the terminal host it ran in went; whether any was.
    async fn terminals(
        &self,
        context: &Context,
        native: &[tsumugi_term::Session],
        now: Option<&str>,
    ) -> Result<bool> {
        let kept = context.call(|store| store.terminals()).await?;
        let mut interrupted = false;
        for kept in kept {
            let id = kept.terminal.id;
            let listed = native.iter().find(|n| n.id == id).map(|n| n.exited);
            let told = crate::restore::fate(listed, kept.generation.as_deref(), now);
            match judged(context, told).await {
                Fate::Interrupted => {
                    context
                        .call(move |store| store.interrupt_terminal(id))
                        .await?;
                    interrupted = true;
                }
                Fate::Ended => context.call(move |store| store.end_terminal(id)).await?,
                Fate::Runs | Fate::Unknown => {}
            }
        }
        Ok(interrupted)
    }

    /// Confirms the warning about Tsumugi's channel when the session's launch
    /// allows it, and records how the session stands while it starts.
    async fn starting(
        &mut self,
        context: &Context,
        record: &Session,
        native: &tsumugi_term::Session,
        screen: &[String],
    ) -> Result<()> {
        let answered = tags::value(&native.tags, CHANNEL_CONFIRMED).is_some();
        let (id, profile, home) = (record.id, record.profile.clone(), record.home.clone());
        let allowed = context
            .call(move |store| store.launch(id))
            .await?
            .and_then(|launch| crate::programs::recorded(&launch, &profile, home.as_deref()).ok())
            .is_some_and(|started| started.claude().confirm_channel_warning);
        if let Some(keys) = channel_warning_keys(record.agent, allowed, answered, screen) {
            // Tagged before pressing: a lost reply must not lead to a second press.
            context
                .daemon
                .tag(native.id, tags::tagged(CHANNEL_CONFIRMED, "1"), Vec::new())
                .await
                .map_err(Error::storage)?;
            context
                .daemon
                .press(native.id, keys)
                .await
                .map_err(Error::storage)?;
            return Ok(());
        }
        let seen = tsumugi_agents::adapter(record.agent).startup_readiness(screen);
        let elapsed =
            Duration::from_millis(crate::delegation::now_ms().saturating_sub(record.started_ms));
        if let Some(readiness) = readiness(seen, elapsed) {
            context
                .call(move |store| store.set_readiness(id, readiness))
                .await?;
        }
        Ok(())
    }

    async fn follow_conversation(
        &mut self,
        context: &Context,
        record: &mut Session,
        native: &tsumugi_term::Session,
    ) -> Result<bool> {
        let adapter = tsumugi_agents::adapter(record.agent);
        // A title that never names the conversation still leaves the rollout
        // it began to find it by.
        let title = native.title.as_deref().unwrap_or_default();
        if !title.is_empty()
            && record
                .conversation
                .as_deref()
                .is_some_and(|known| adapter.conversation_matches_title(title, known))
        {
            self.resolved.remove(&record.id);
            let conversation = record
                .conversation
                .clone()
                .expect("matched known conversation");
            Self::publish_conversation(context, record, native, &conversation).await?;
            return Ok(true);
        }
        let id = record.id;
        let resolved = self
            .resolved
            .remove(&id)
            .filter(|(asked, _)| asked == title)
            .map(|(_, conversation)| conversation);
        if let Some(conversation) = adapter.conversation_title(title).or(resolved) {
            Self::publish_conversation(context, record, native, &conversation).await?;
            return Ok(true);
        }
        if record.agent == Agent::Codex
            && !adapter.conversation_title_needs_lookup(title)
            && let Some(conversation) = record.conversation.clone()
        {
            Self::publish_conversation(context, record, native, &conversation).await?;
            return Ok(false);
        }
        // Antigravity names its conversation to the work host itself, which
        // only has to be shown as the terminal's identity.
        if record.agent == Agent::Antigravity
            && let Some(conversation) = record.conversation.clone()
        {
            Self::publish_conversation(context, record, native, &conversation).await?;
            return Ok(true);
        }
        let discovering = record.conversation.is_none();
        if (discovering || adapter.conversation_title_needs_lookup(title))
            && self.looking.insert(id)
        {
            let (context, title, cwd) = (
                context.clone(),
                title.to_owned(),
                record.started_dir().to_path_buf(),
            );
            let (profile, home) = (record.profile.clone(), record.home.clone());
            let started_ms = record.started_ms;
            self.lookups.spawn(async move {
                let Ok(Some(launch)) = context.call(move |store| store.launch(id)).await else {
                    return (id, title, None);
                };
                let Ok(started) = crate::programs::recorded(&launch, &profile, home.as_deref())
                else {
                    return (id, title, None);
                };
                let mut conversation = adapter
                    .resolve_conversation(started.clone(), cwd.clone(), title.clone())
                    .await;
                if conversation.is_none() && discovering {
                    let taken = context
                        .call(|store| {
                            Ok(store
                                .sessions()?
                                .into_iter()
                                .filter_map(|s| s.conversation)
                                .collect::<Vec<_>>())
                        })
                        .await
                        .unwrap_or_default();
                    conversation = adapter
                        .discover_conversation(
                            started,
                            crate::paths::home(),
                            cwd,
                            started_ms,
                            taken,
                        )
                        .await;
                }
                (id, title, conversation)
            });
        }
        Ok(false)
    }

    /// Keeps the delegation record and the terminal's visible identity in
    /// step once a conversation has been confirmed by a title or rollout.
    async fn publish_conversation(
        context: &Context,
        record: &mut Session,
        native: &tsumugi_term::Session,
        conversation: &str,
    ) -> Result<()> {
        if record.conversation.as_deref() != Some(conversation) {
            let (id, learned) = (record.id, conversation.to_owned());
            context
                .call(move |store| store.learn_conversation(id, &learned))
                .await?;
            record.conversation = Some(conversation.to_owned());
        }
        if crate::sessions::conversation_of(native).as_deref() != Some(conversation) {
            context
                .daemon
                .tag(
                    native.id,
                    crate::sessions::conversation_tags(conversation),
                    tags::holding(&native.tags, crate::sessions::CONVERSATION),
                )
                .await
                .map_err(Error::storage)?;
        }
        Ok(())
    }

    /// Hands a Codex session its oldest waiting message through Codex's own queue.
    async fn deliver(&mut self, context: &Context, record: &Session) -> Result<()> {
        let Some(conversation) = record.conversation.clone() else {
            return Ok(());
        };
        if self.delivering.contains(&record.id) {
            return Ok(());
        }
        let id = record.id;
        if context.call(move |store| store.has_budget(id)).await?
            && let Some(terminal) = record.terminal
        {
            let screen = context
                .daemon
                .visible(terminal)
                .await
                .map_err(Error::storage)?;
            let adapter = tsumugi_agents::adapter(record.agent);
            // A guarded Codex uses its stop hook to take messages during a
            // turn. Queuing a native follow-up now would run it before a
            // reached limit can be checked at the end of the turn.
            if adapter.dialog_open(&screen) || adapter.screen_state(&screen) != Some(State::Idle) {
                return Ok(());
            }
        }
        let next = context
            .call(move |store| formatted(store, id, next_delivery))
            .await?;
        let Some((message, text, started)) = next else {
            return Ok(());
        };
        self.delivering.insert(id);
        let (context, cwd) = (context.clone(), record.started_dir().to_path_buf());
        self.deliveries.spawn(async move {
            let handed = crate::execution::deliver(started, cwd, conversation, text).await;
            if handed.is_ok() {
                let message = message.id;
                let _ = context.call(move |store| store.delivered(message)).await;
            }
            (id, false)
        });
        Ok(())
    }

    /// Hands an Antigravity session that waits at its input its oldest
    /// waiting message through its language server, which its hooks told
    /// where to find. A session that works is left to its hooks, which hand
    /// it the message as its turn goes on or ends. One whose hooks have not
    /// told yet, as a conversation just resumed, has the message typed at its
    /// input instead: the turn that starts tells its hooks where to find it.
    async fn hand_over(
        &mut self,
        context: &Context,
        record: &Session,
        terminal: u128,
    ) -> Result<()> {
        let id = record.id;
        if self.delivering.contains(&id) || self.cooling.contains_key(&id) {
            return Ok(());
        }
        let endpoint = context.antigravity.endpoint(id);
        let conversation = record.conversation.clone();
        if endpoint.is_some() && conversation.is_none() {
            return Ok(());
        }
        if context
            .call(move |store| store.next_undelivered(id))
            .await?
            .is_none()
        {
            return Ok(());
        }
        let screen = context
            .daemon
            .visible(terminal)
            .await
            .map_err(Error::storage)?;
        if tsumugi_agents::adapter(record.agent).screen_state(&screen) != Some(State::Idle) {
            return Ok(());
        }
        let Some((message, text, started)) = context
            .call(move |store| formatted(store, id, take_delivery))
            .await?
        else {
            return Ok(());
        };
        self.delivering.insert(id);
        let (Some(endpoint), Some(conversation)) = (endpoint, conversation) else {
            let (context, native) = (context.clone(), crate::sessions::hex(terminal));
            self.deliveries.spawn(async move {
                let typed = crate::asks::submit_prompt(
                    &native,
                    Agent::Antigravity,
                    &text,
                    &[],
                    None,
                    false,
                )
                .await;
                // An unconfirmed prompt may have been typed: handing it again
                // could show it twice.
                let failed = typed.is_err();
                if let Err(error) = typed {
                    tracing::warn!(%error, "cannot type a message at Antigravity's input");
                    let message = message.id;
                    let _ = context.call(move |store| store.requeue(message)).await;
                }
                (id, failed)
            });
            return Ok(());
        };
        let (context, cwd) = (context.clone(), record.started_dir().to_path_buf());
        self.deliveries.spawn(async move {
            let handed = tsumugi_agents::antigravity::Antigravity::send(
                &started,
                cwd,
                &endpoint,
                &conversation,
                &text,
            )
            .await;
            let failed = match handed {
                Ok(()) => false,
                Err(error) => {
                    tracing::warn!(%error, "cannot hand a message to Antigravity");
                    let message = message.id;
                    let hooks = context.antigravity.clone();
                    let _ = context
                        .call(move |store| {
                            hooks.forget_endpoint(id, &endpoint);
                            store.requeue(message)
                        })
                        .await;
                    true
                }
            };
            (id, failed)
        });
        Ok(())
    }
}

type Pending = (Message, Option<Session>, tsumugi_agents::AgentContext);

fn formatted(
    store: &mut Store,
    id: SessionId,
    read: fn(&mut Store, SessionId) -> Result<Option<Pending>>,
) -> Result<Option<(Message, String, tsumugi_agents::AgentContext)>> {
    read(store, id)?
        .map(|(message, sender, started)| {
            let text = delivery(store, &message, sender.as_ref())?.content;
            Ok((message, text, started))
        })
        .transpose()
}

/// How long a message that could not be handed to an Antigravity session
/// waits before it is tried again.
const HANDING_OVER_AGAIN: Duration = Duration::from_secs(30);

/// Takes the oldest message waiting for `id`, with its sender and the
/// context it is handed over in, as [`next_delivery`] reads them; the
/// message is marked delivered, so that a hook does not hand it over again.
fn take_delivery(store: &mut Store, id: SessionId) -> Result<Option<Pending>> {
    let (Some(launch), Some(recipient)) = (store.launch(id)?, store.session(id)?) else {
        return Ok(None);
    };
    let started = crate::programs::recorded(&launch, &recipient.profile, recipient.home.as_deref())
        .map_err(Error::storage)?;
    Ok(store
        .take_next(id)?
        .map(|(message, sender)| (message, sender, started)))
}

/// The oldest message waiting for `id`, its sender, and the context it is
/// handed over in: that of the profile `id` was recorded as started from,
/// in the login it was recorded as running in, as the settings it was
/// started with say, whatever they say now, as another login's queue does
/// not know the session.
fn next_delivery(store: &mut Store, id: SessionId) -> Result<Option<Pending>> {
    let Some((message, sender)) = next_message(store, id)? else {
        return Ok(None);
    };
    let (Some(launch), Some(recipient)) = (store.launch(id)?, store.session(id)?) else {
        return Ok(None);
    };
    let started = crate::programs::recorded(&launch, &recipient.profile, recipient.home.as_deref())
        .map_err(Error::storage)?;
    Ok(Some((message, sender, started)))
}

/// How a starting session stands, from what its adapter read on its screen
/// and how long it has been starting; `None` while that tells nothing yet.
fn readiness(seen: Option<StartupReadiness>, elapsed: Duration) -> Option<Readiness> {
    match seen {
        Some(StartupReadiness::Ready) => Some(Readiness::Ready),
        Some(
            StartupReadiness::AwaitingTrust
            | StartupReadiness::AwaitingPermission
            | StartupReadiness::AwaitingInput,
        ) => Some(Readiness::Waiting),
        Some(StartupReadiness::Stalled) => Some(Readiness::Stalled),
        Some(StartupReadiness::Spawned) | None => (elapsed >= STALL).then_some(Readiness::Stalled),
    }
}

/// The keys that confirm Claude Code's warning about loading development
/// channels on `screen`, when `allowed`, not yet `answered` for this launch,
/// and the warning names Tsumugi's own channel and nothing else.
fn channel_warning_keys(
    agent: Agent,
    allowed: bool,
    answered: bool,
    screen: &[String],
) -> Option<&'static [u8]> {
    let ours = || {
        tsumugi_agents::claude::dialog::development_channels(screen)
            .is_some_and(|channels| channels == [CLAUDE_CHANNEL])
    };
    (agent == Agent::Claude && allowed && !answered && ours()).then_some(b"\r")
}

/// Whether `agent`'s conversation is found by its terminal's title or by
/// the conversation it began, for nothing Tsumugi gave it tags it.
fn looked_up(agent: Agent) -> bool {
    matches!(agent, Agent::Codex | Agent::Cursor | Agent::Antigravity)
}

#[cfg(test)]
mod tests;
