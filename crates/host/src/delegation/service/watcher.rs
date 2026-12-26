//! The watch kept on every recorded session: how it starts, whether it still
//! runs, the conversation it holds, and the messages handed over to Codex's
//! queue and to Antigravity's idle conversations.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use futures_util::FutureExt;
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

const RESPONSE: Duration = Duration::from_secs(1);

async fn bounded<T>(call: impl Future<Output = tsumugi_term::Result<T>>) -> Result<T> {
    tokio::time::timeout(RESPONSE, call)
        .await
        .map_err(Error::storage)?
        .map_err(Error::storage)
}

async fn confirm(
    tag: impl Future<Output = tsumugi_term::Result<()>>,
    press: impl Future<Output = tsumugi_term::Result<()>>,
) -> Result<()> {
    // Never poll the press unless the tag was acknowledged. A lost reply
    // may leave confirmation to the user, but cannot cause a second press.
    bounded(tag).await?;
    bounded(press).await
}

async fn judged(told: Fate, draining: impl Future<Output = Option<bool>>) -> Fate {
    if told != Fate::Ended {
        return told;
    }
    crate::restore::settled(told, draining.await)
}

fn should_warn(last: &mut Option<String>, result: &Result<()>) -> bool {
    let error = result.as_ref().err().map(ToString::to_string);
    let warn = error.is_some() && *last != error;
    *last = error;
    warn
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
        if should_warn(&mut last_error, &result) {
            tracing::warn!(error = last_error.as_deref(), "cannot watch sessions");
        }
    }
}

#[derive(Default)]
struct Watcher {
    sessions: HashMap<SessionId, SessionWatch>,
    terminal_errors: HashMap<u128, String>,
}

#[derive(Default)]
struct SessionWatch {
    last_error: Option<String>,
    retry_exit: bool,
    deliveries: tokio::task::JoinSet<bool>,
    cooling: Option<Instant>,
    next_discovery: Option<Instant>,
    lookups: tokio::task::JoinSet<(String, Option<String>)>,
    resolved: Option<(String, String)>,
}

impl Watcher {
    async fn tick(&mut self, context: &Context) -> Result<()> {
        self.listed(
            context,
            context.daemon.sessions(),
            |id| context.daemon.visible(id),
            context.daemon.draining(),
        )
        .await
    }

    async fn listed<F: Future<Output = tsumugi_term::Result<Vec<String>>>>(
        &mut self,
        context: &Context,
        listing: impl Future<Output = tsumugi_term::Result<Vec<tsumugi_term::Session>>>,
        visible: impl Fn(u128) -> F,
        draining: impl Future<Output = tsumugi_term::Result<bool>>,
    ) -> Result<()> {
        // A terminal attached after the daemon took its snapshot would
        // look like a missing terminal if we read the records second.
        let antigravity = context.antigravity.clone();
        let (terminals, records, waiting, budgets) = context
            .call(move |store| {
                let terminals = store.terminals()?;
                let records = store.watched_records()?;
                antigravity.discard_ended(&records);
                Ok((
                    terminals,
                    records,
                    store.waiting_recipients()?,
                    store.guarded_sessions()?,
                ))
            })
            .await?;
        let native = tokio::time::timeout(Duration::from_secs(3), listing)
            .await
            .map_err(|_| Error::storage("the terminal daemon did not answer"))?
            .map_err(Error::storage)?;
        let now = context.daemon.generation();
        // Ask once after the listing, and only if something appears to have ended.
        let draining = async { bounded(draining).await.ok() }.shared();
        let mut interrupted = self
            .terminals(
                context,
                terminals,
                &native,
                now.as_deref(),
                draining.clone(),
            )
            .await?;
        // Each check owns its state so a silent screen costs one timeout
        // across the listing, while other sessions keep making progress.
        let mut checks = Vec::new();
        for (record, terminal) in records
            .iter()
            .filter(|record| !record.ended)
            .filter_map(|record| Some((record, record.terminal?)))
        {
            let mut watch = self.sessions.remove(&record.id).unwrap_or_default();
            let budget = budgets.get(&record.id);
            let listing = Listing {
                native: native.iter().find(|n| n.id == terminal),
                generation: now.as_deref(),
                waiting: waiting.contains(&record.id) && !matches!(budget, Some(Some(_))),
                guarded: budget.is_some(),
            };
            let draining = draining.clone();
            let visible = &visible;
            checks.push(async move {
                watch.collect();
                let result = watch
                    .check(context, record.clone(), listing, visible, draining)
                    .await;
                let interrupted = matches!(result, Ok(true));
                if should_warn(&mut watch.last_error, &result.map(drop)) {
                    tracing::warn!(
                        session = %record.id,
                        error = watch.last_error.as_deref(),
                        "cannot watch session"
                    );
                }
                (record.id, watch, interrupted)
            });
        }
        // An in-flight delivery may still have to record its outcome.
        for (_, mut ended) in self.sessions.drain() {
            ended.deliveries.detach_all();
        }
        for (id, watch, lost) in futures_util::future::join_all(checks).await {
            interrupted |= lost;
            self.sessions.insert(id, watch);
        }
        if !interrupted {
            return Ok(());
        }
        let restore = context
            .settings()
            .map_or(RestoreSessions::Ask, |settings| settings.restore_sessions);
        if restore != RestoreSessions::Ask {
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

    /// Records each terminal the terminal host no longer holds as ended, or
    /// as interrupted when the terminal host it ran in went; whether any was.
    async fn terminals(
        &mut self,
        context: &Context,
        kept: Vec<crate::delegation::store::KeptTerminal>,
        native: &[tsumugi_term::Session],
        now: Option<&str>,
        draining: impl Future<Output = Option<bool>> + Clone,
    ) -> Result<bool> {
        let mut interrupted = false;
        let mut errors = HashMap::new();
        for kept in kept {
            let id = kept.terminal.id;
            let listed = native.iter().find(|n| n.id == id).map(|n| n.exited);
            let told = crate::restore::fate(listed, kept.generation.as_deref(), now);
            let fate = judged(told, draining.clone()).await;
            let result = match fate {
                Fate::Interrupted => {
                    context
                        .call(move |store| store.interrupt_terminal(id))
                        .await
                }
                Fate::Ended => context.call(move |store| store.end_terminal(id)).await,
                Fate::Runs | Fate::Unknown => continue,
            };
            if let Err(error) = result {
                let error = error.to_string();
                if self.terminal_errors.get(&id) != Some(&error) {
                    tracing::warn!(terminal = %id, %error, "cannot watch terminal");
                }
                errors.insert(id, error);
            } else {
                interrupted |= fate == Fate::Interrupted;
            }
        }
        self.terminal_errors = errors;
        Ok(interrupted)
    }
}

struct Listing<'a> {
    native: Option<&'a tsumugi_term::Session>,
    generation: Option<&'a str>,
    waiting: bool,
    guarded: bool,
}

impl SessionWatch {
    /// Whether this session was interrupted and needs a restore decision.
    async fn check<F: Future<Output = tsumugi_term::Result<Vec<String>>>>(
        &mut self,
        context: &Context,
        mut record: Session,
        listing: Listing<'_>,
        visible: impl Fn(u128) -> F,
        draining: impl Future<Output = Option<bool>>,
    ) -> Result<bool> {
        let listed = listing.native;
        let now = listing.generation;
        let terminal = record.terminal.expect("watched terminal");

        if listed.is_none_or(|native| native.exited) {
            let id = record.id;
            let told = crate::restore::fate(
                listed.map(|native| native.exited),
                record.generation.as_deref(),
                now,
            );
            match judged(told, draining).await {
                Fate::Interrupted => {
                    context.call(move |store| store.interrupt(id)).await?;
                    return Ok(true);
                }
                Fate::Ended if crate::restore::exited_on_its_own(listed.map(|n| n.exited)) => {
                    // What the program last wrote is why it left: the
                    // terminal host reports no exit code.
                    let screen = match tokio::time::timeout(RESPONSE, visible(terminal)).await {
                        Err(error) if !self.retry_exit => {
                            self.retry_exit = true;
                            return Err(Error::storage(error));
                        }
                        Ok(Ok(screen)) => screen,
                        _ => Vec::new(),
                    };
                    let exit = tsumugi_model::Exit::seen(crate::delegation::now_ms(), &screen);
                    context
                        .call(move |store| store.exit(id, Some(exit)))
                        .await?;
                }
                Fate::Ended => context.call(move |store| store.end(id)).await?,
                Fate::Runs | Fate::Unknown => {}
            }
            return Ok(false);
        }
        self.retry_exit = false;
        let native = listed.expect("a listed terminal that runs");
        if record.readiness != Readiness::Ready {
            let screen = bounded(visible(terminal)).await?;
            self.starting(context, &record, native, &screen).await?;
        }
        if looked_up(record.agent) {
            let current = self
                .follow_conversation(context, &mut record, native)
                .await?;
            if !listing.waiting {
                return Ok(false);
            }
            if record.agent == Agent::Codex && current && record.readiness == Readiness::Ready {
                self.deliver(context, &record, listing.guarded).await?;
            }
            if record.agent == Agent::Antigravity && record.readiness == Readiness::Ready {
                self.hand_over(context, &record, terminal).await?;
            }
        } else {
            SessionWatch::learn_tagged_conversation(context, &mut record, native).await?;
        }

        Ok(false)
    }

    // Without an id Codex must check the entire tree to rule out a second
    // match. Title resolution can still proceed while discovery waits.
    fn discovery_due(&mut self, agent: Agent, now: Instant) -> bool {
        if agent != Agent::Codex {
            return true;
        }
        if self.next_discovery.is_some_and(|at| now < at) {
            return false;
        }
        self.next_discovery = Some(now + Duration::from_secs(2));
        true
    }

    fn collect(&mut self) {
        if let Some(Ok(true)) = self.deliveries.try_join_next() {
            self.cooling = Some(Instant::now() + HANDING_OVER_AGAIN);
        }
        if let Some(Ok((title, Some(conversation)))) = self.lookups.try_join_next() {
            self.resolved = Some((title, conversation));
        }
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
            confirm(
                context
                    .daemon
                    .tag(native.id, tags::tagged(CHANNEL_CONFIRMED, "1"), Vec::new()),
                context.daemon.press(native.id, keys),
            )
            .await?;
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
            self.resolved = None;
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
            .take()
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
        if !self.lookups.is_empty() {
            return Ok(false);
        }
        let discovering =
            record.conversation.is_none() && self.discovery_due(record.agent, Instant::now());
        if discovering || adapter.conversation_title_needs_lookup(title) {
            let (context, title, cwd) = (
                context.clone(),
                title.to_owned(),
                record.started_dir().to_path_buf(),
            );
            let (profile, home) = (record.profile.clone(), record.home.clone());
            let started_ms = record.started_ms;
            self.lookups.spawn(async move {
                let Ok(Some(launch)) = context.call(move |store| store.launch(id)).await else {
                    return (title, None);
                };
                let Ok(started) = crate::programs::recorded(&launch, &profile, home.as_deref())
                else {
                    return (title, None);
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
                (title, conversation)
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
            bounded(context.daemon.tag(
                native.id,
                crate::sessions::conversation_tags(conversation),
                tags::holding(&native.tags, crate::sessions::CONVERSATION),
            ))
            .await?;
        }
        Ok(())
    }

    /// Hands a Codex session its oldest waiting message through Codex's own queue.
    async fn deliver(&mut self, context: &Context, record: &Session, guarded: bool) -> Result<()> {
        let Some(conversation) = record.conversation.clone() else {
            return Ok(());
        };
        if !self.deliveries.is_empty() {
            return Ok(());
        }
        let id = record.id;
        if guarded && let Some(terminal) = record.terminal {
            let screen = bounded(context.daemon.visible(terminal)).await?;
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
        let (context, cwd) = (context.clone(), record.started_dir().to_path_buf());
        self.deliveries.spawn(async move {
            let handed = crate::execution::deliver(started, cwd, conversation, text).await;
            if handed.is_ok() {
                let message = message.id;
                let _ = context.call(move |store| store.delivered(message)).await;
            }
            false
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
        if !self.deliveries.is_empty() || self.cooling.is_some_and(|until| until > Instant::now()) {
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
        let screen = bounded(context.daemon.visible(terminal)).await?;
        if tsumugi_agents::adapter(record.agent).screen_state(&screen) != Some(State::Idle) {
            return Ok(());
        }
        let Some((message, text, started)) = context
            .call(move |store| formatted(store, id, take_delivery))
            .await?
        else {
            return Ok(());
        };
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
                failed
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
            match handed {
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
            }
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

#[tokio::test]
async fn uninterrupted_listing_never_reads_settings() {
    let (_dir, mut context, _, _) = super::fixtures::conversation_watch("poll");
    context.settings = std::sync::Arc::new(|| panic!("unexpected restore settings read"));
    Watcher::default()
        .listed(
            &context,
            async { Ok(Vec::new()) },
            |_| async { Ok(Vec::new()) },
            async { Ok(false) },
        )
        .await
        .unwrap();
}

#[cfg(test)]
mod tests;
