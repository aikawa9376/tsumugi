//! The work host's inbox for review feedback on tracked pull requests.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use tokio::sync::{Mutex as Gate, Notify};
use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
use tsumugi_model::{PullState, Worktree};
use tsumugi_protocol::{
    Answer, Change, PullRequestComment, PullRequestCommentDelivery, PullRequestCommentSelection,
    PullRequestCommentSummary, PullRequestCommentsDraftClaim,
};
use tsumugi_vcs::github::{self, PullCommentHead, PullComments};

use crate::delegation::app::{root, with_store};
use crate::watch::Watched;

pub(crate) mod destination;
mod inbox;
use destination::Checkout;
use inbox::Queued;
pub(crate) use inbox::{Inbox, Noticed, quote, quoted};

const CHECKS: Duration = Duration::from_secs(4);
const INTERVAL: Duration = Duration::from_secs(5 * 60);
const GIT_INTERVAL: Duration = Duration::from_secs(60);
const READ_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(crate) struct Watch {
    slots: Mutex<BTreeMap<PullKey, Arc<Slot>>>,
    inventory: Mutex<Inventory>,
    changed: Notify,
    reads: Mutex<BTreeMap<PullKey, Weak<Gate<()>>>>,
    delivery: Gate<BTreeMap<String, Instant>>,
    // Never publish an older view after a newer one from another slot.
    publication: Mutex<Option<Vec<PullRequestCommentSummary>>>,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Watch").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Inventory {
    checkouts: Vec<Checkout>,
    pulls: BTreeMap<PullKey, PullCommentHead>,
}

impl Watch {
    pub(crate) async fn github_feedback(
        &self,
        key: &PullKey,
        closed: bool,
    ) -> Result<PullComments, String> {
        let gate = {
            let mut reads = lock(&self.reads);
            reads.retain(|_, gate| gate.strong_count() > 0);
            if let Some(gate) = reads.get(key).and_then(Weak::upgrade) {
                gate
            } else {
                let gate = Arc::new(Gate::new(()));
                reads.insert(key.clone(), Arc::downgrade(&gate));
                gate
            }
        };
        let _read = gate.lock().await;
        tokio::time::timeout(READ_TIMEOUT, github::read_pull_comments(key, closed))
            .await
            .unwrap_or_else(|_| Err("Reading pull request comments from GitHub timed out".into()))
    }

    fn slot(&self, key: &PullKey, source: &LinkedPull) -> Arc<Slot> {
        let mut slots = lock(&self.slots);
        let slot = slots
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Slot::new(source)));
        lock(&slot.status).source(source);
        slot.clone()
    }

    fn find(&self, watched: &Watched, key: &PullKey) -> Option<Arc<Slot>> {
        let linked = links(watched).remove(key);
        let discovered = lock(&self.inventory)
            .pulls
            .get(key)
            .map(|head| head.pull.clone());
        Some(self.slot(key, &linked.or(discovered)?))
    }

    fn publish(&self, watched: &Watched) -> bool {
        let mut last = lock(&self.publication);
        let pulls = lock(&self.slots)
            .values()
            .filter_map(|slot| lock(&slot.status).summary.clone())
            .collect::<Vec<_>>();
        if last.as_ref() == Some(&pulls) {
            drop(last);
            return false;
        }
        let previous = last.replace(pulls.clone());
        watched.record([Change::PullRequestInbox(pulls)]);
        drop(last);
        drop(previous);
        true
    }

    /// A pull tab can provide a newer stage for work already being followed.
    pub(crate) fn sight(&self, watched: &Watched, link: &LinkedPull) {
        let Ok(key) = github::checked_pull_key(&link.key.repository, link.key.number) else {
            return;
        };
        if let Some(slot) = self.find(watched, &key) {
            lock(&slot.status).stage(link.stage);
            self.publish(watched);
            self.changed.notify_one();
        }
    }

    pub(crate) fn hint(&self, watched: &Watched, key: &PullKey) {
        if let Some(slot) = self.find(watched, key) {
            lock(&slot.status).hinted = true;
            self.changed.notify_one();
        }
    }
}

struct Slot {
    inbox: Gate<Option<Inbox>>,
    status: Mutex<Status>,
}

struct Status {
    due: Instant,
    read_at: Option<Instant>,
    failures: u32,
    error: Option<String>,
    hinted: bool,
    closed: bool,
    source_stage: Option<PullStage>,
    summary: Option<PullRequestCommentSummary>,
    work: bool,
}

impl Status {
    fn stage(&mut self, stage: Option<PullStage>) {
        let Some(stage) = stage else { return };
        let closed = matches!(stage, PullStage::Closed | PullStage::Merged);
        if closed {
            self.summary = None;
        } else if self.closed {
            self.hinted = true;
        }
        self.closed = closed;
    }

    fn source(&mut self, pull: &LinkedPull) {
        if !pull.stale && pull.stage != self.source_stage {
            self.source_stage = pull.stage;
            self.stage(pull.stage);
        }
    }

    fn due(&self, now: Instant) -> bool {
        (self.hinted && self.failures == 0) || ((!self.closed || self.hinted) && self.due <= now)
    }

    fn failed(&mut self, error: String) {
        self.failures = (self.failures + 1).min(5);
        self.due = Instant::now() + retry_delay(self.failures);
        self.error = Some(error);
        if let Some(summary) = &mut self.summary {
            summary.pull.stale = true;
        }
    }
}

impl Slot {
    fn new(pull: &LinkedPull) -> Self {
        let mut status = Status {
            due: Instant::now(),
            read_at: None,
            failures: 0,
            error: None,
            hinted: false,
            closed: false,
            source_stage: None,
            summary: None,
            work: true,
        };
        status.source(pull);
        Self {
            inbox: Gate::new(None),
            status: Mutex::new(status),
        }
    }

    async fn load<'a>(
        &self,
        key: &PullKey,
        cache: &'a mut Option<Inbox>,
    ) -> Result<&'a mut Inbox, String> {
        if cache.is_none() {
            let key = key.clone();
            let row = with_store(&root(), move |store| store.pull_request_inbox(&key))
                .await
                .map_err(|error| error.message)?;
            self.update(&row);
            *cache = Some(row);
        }
        Ok(cache.as_mut().expect("the inbox was loaded"))
    }

    fn update(&self, inbox: &Inbox) {
        let mut status = lock(&self.status);
        let stale = status.error.is_some();
        status.work = inbox.needs_delivery();
        status.summary = inbox
            .head
            .as_ref()
            .filter(|_| inbox.open() && !status.closed)
            .and_then(|head| {
                let mut pull = head.pull.clone();
                pull.stale = stale;
                inbox.summary(pull)
            });
    }

    async fn save(&self, key: &PullKey, held: &mut Inbox, next: Inbox) -> Result<(), String> {
        let key = key.clone();
        *held = with_store(&root(), move |store| {
            store.keep_pull_request_inbox(&key, &next)?;
            Ok(next)
        })
        .await
        .map_err(|error| error.message)?;
        self.update(held);
        Ok(())
    }

    /// Force a fresh read for a handoff. A read finished while this request
    /// was waiting for the per-pull gate already provides that freshness.
    async fn refresh(
        &self,
        watched: &Watched,
        key: &PullKey,
        state: &mut Inbox,
        force_since: Option<Instant>,
    ) -> Result<(), String> {
        {
            let mut status = lock(&self.status);
            if status.failures > 0 && status.due > Instant::now() {
                return Err(status
                    .error
                    .clone()
                    .unwrap_or_else(|| "GitHub refresh is backing off".into()));
            }
            let force = force_since.is_some_and(|since| status.read_at.is_none_or(|at| at < since));
            if !status.due(Instant::now()) && !force {
                return Ok(());
            }
            status.hinted = false;
        }
        let started = Instant::now();
        let result = watched
            .pull_request_comments()
            .github_feedback(key, false)
            .await;
        let finished_ms = tsumugi_model::time::now_ms();
        let result = match result {
            Ok(read) => {
                let mut next = state.clone();
                let closed = read.head.state != PullState::Open;
                let link = read.head.pull.clone();
                next.refresh(read);
                let saved = if &next == state {
                    Ok(())
                } else {
                    self.save(key, state, next).await
                };
                if saved.is_ok() {
                    {
                        let mut status = lock(&self.status);
                        let now = Instant::now();
                        status.read_at = Some(now);
                        status.due = now + INTERVAL + Duration::from_secs(key.number % 37);
                        status.failures = 0;
                        status.error = None;
                        status.closed = closed;
                    }
                }
                publish_stage(watched, key, Some(link), started, finished_ms).await;
                saved
            }
            Err(error) => {
                publish_stage(watched, key, None, started, finished_ms).await;
                Err(error)
            }
        };
        if let Err(error) = &result {
            lock(&self.status).failed(error.clone());
        }
        self.update(state);
        result
    }

    fn unavailable(&self, inbox: &Inbox) -> Option<String> {
        let status = lock(&self.status);
        if status.closed
            || inbox
                .head
                .as_ref()
                .is_some_and(|head| head.state != PullState::Open)
        {
            Some("The pull request is closed or merged".into())
        } else {
            status.error.clone()
        }
    }
}

fn retry_delay(failures: u32) -> Duration {
    INTERVAL * 2_u32.pow(failures.saturating_sub(1))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn links(watched: &Watched) -> BTreeMap<PullKey, LinkedPull> {
    watched
        .host()
        .work()
        .tree()
        .linked_pulls
        .values()
        .flatten()
        .filter_map(|link| {
            Some((
                github::checked_pull_key(&link.key.repository, link.key.number).ok()?,
                link.clone(),
            ))
        })
        .collect()
}

async fn publish_stage(
    watched: &Watched,
    key: &PullKey,
    link: Option<LinkedPull>,
    started: Instant,
    finished_ms: u64,
) {
    let root = root();
    let key = key.clone();
    let result = with_store(&root, move |store| {
        store.observe_linked_pull(&key, link.as_ref(), started, finished_ms)
    })
    .await;
    let result = match result {
        Ok(true) => crate::local_issues::publish_at(watched, &root).await,
        Ok(false) => return,
        Err(error) => Err(error),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "Cannot publish pull request feedback stage");
    }
}

async fn preferred(key: &PullKey) -> Result<Vec<(PathBuf, String)>, String> {
    let key = key.clone();
    with_store(&root(), move |store| store.pull_request_checkouts(&key))
        .await
        .map_err(|error| error.message)
}

fn known_trees(watched: &Watched) -> Vec<Worktree> {
    destination::trees(watched.host().work().tree().tree())
}

async fn match_checkout(
    watched: &Watched,
    key: &PullKey,
    head: &PullCommentHead,
) -> Result<(PathBuf, Vec<(PathBuf, String)>), String> {
    let keep = preferred(key).await?;
    let current = destination::checkouts(known_trees(watched)).await;
    let path = destination::choose(head, &current, &keep)?
        .tree
        .path
        .clone();
    if !destination::verify(&path, head, &keep).await {
        return Err("The pull request's worktree changed".into());
    }
    Ok((path, keep))
}

pub(crate) async fn read(watched: &Watched, key: PullKey) -> Result<Answer, String> {
    let key = github::checked_pull_key(&key.repository, key.number)?;
    let watch = watched.pull_request_comments();
    let slot = watch
        .find(watched, &key)
        .ok_or("The work host does not follow this pull request")?;
    let mut held = slot.inbox.lock().await;
    let inbox = slot.load(&key, &mut held).await?;
    let refreshed = slot.refresh(watched, &key, inbox, None).await;
    let preferred = preferred(&key).await?;
    let current = destination::checkouts(known_trees(watched)).await;
    let destination = inbox
        .head
        .as_ref()
        .ok_or_else(|| "The work host has no pull request reading yet".to_string())
        .and_then(|head| destination::choose(head, &current, &preferred));
    let draft = inbox
        .draft
        .as_ref()
        .filter(|draft| {
            !draft.claimed
                && inbox.open()
                && !lock(&slot.status).closed
                && destination
                    .as_ref()
                    .is_ok_and(|dir| dir.tree.path == draft.view.worktree)
        })
        .map(|draft| draft.view.clone());
    let pending = inbox.pending();
    let send_unavailable = slot
        .unavailable(inbox)
        .or_else(|| destination.err())
        .or_else(|| {
            let uncertain =
                inbox.uncertain || inbox.draft.as_ref().is_some_and(|draft| draft.claimed);
            (uncertain && pending.is_empty())
                .then(|| "A previous feedback handoff could not be confirmed".into())
        });
    let projects = destination::projects(watched, &key, inbox.head.as_ref(), &preferred, &current);
    watch.publish(watched);
    Ok(Answer::PullRequestComments {
        pending,
        draft,
        projects,
        stale: refreshed.is_err(),
        send_unavailable,
    })
}

pub(crate) async fn send(
    watched: &Watched,
    key: PullKey,
    entries: Vec<PullRequestCommentSelection>,
) -> Result<Answer, String> {
    let requested = Instant::now();
    let key = github::checked_pull_key(&key.repository, key.number)?;
    let watch = watched.pull_request_comments();
    let slot = watch
        .find(watched, &key)
        .ok_or("The work host does not follow this pull request")?;
    let mut held = slot.inbox.lock().await;
    let inbox = slot.load(&key, &mut held).await?;
    if lock(&slot.status).closed {
        return Err("The pull request is closed or merged".into());
    }
    let refreshed = slot.refresh(watched, &key, inbox, Some(requested)).await;
    watch.publish(watched);
    refreshed?;
    if let Some(reason) = slot.unavailable(inbox) {
        return Err(reason);
    }
    let remarks = inbox.select(&entries)?;
    let head = inbox
        .head
        .as_ref()
        .ok_or("The work host has no pull request reading yet")?;
    let (path, _preferred) = match_checkout(watched, &key, head).await?;
    let answer = accept(watched, &key, &slot, inbox, remarks, path).await?;
    watch.publish(watched);
    watch.changed.notify_one();
    Ok(answer)
}

async fn accept(
    watched: &Watched,
    key: &PullKey,
    slot: &Slot,
    inbox: &mut Inbox,
    entries: Vec<PullRequestComment>,
    worktree: PathBuf,
) -> Result<Answer, String> {
    let head = inbox
        .head
        .as_ref()
        .ok_or("The work host has no pull request reading yet")?;
    let text = inbox::prompt(&head.pull, &entries);
    let ids = entries.into_iter().map(|entry| entry.id).collect();
    let mut next = inbox.clone();
    let delivery = if let Some(session) = destination::agent(watched, &worktree) {
        let index = next.queued.len();
        next.queue(Queued {
            session: session.id.clone(),
            worktree,
            ids,
            text,
        });
        slot.save(key, inbox, next).await?;
        let has_earlier = inbox
            .queued
            .iter()
            .take(index)
            .any(|q| q.session == session.id);
        let handed = if has_earlier {
            Ok(Handoff::Waiting)
        } else {
            dispatch(watched, key, slot, inbox, index, false).await
        };
        match handed {
            Ok(Handoff::Draft(revision)) => PullRequestCommentDelivery::Draft { revision },
            Ok(Handoff::Delivered) => PullRequestCommentDelivery::Session {
                session: session.id,
                queued: false,
            },
            Ok(Handoff::Waiting) => PullRequestCommentDelivery::Session {
                session: session.id,
                queued: true,
            },
            Err(_) if inbox.queued.get(index).is_some() => PullRequestCommentDelivery::Session {
                session: session.id,
                queued: true,
            },
            Err(text) => return Ok(Answer::Unconfirmed { text }),
        }
    } else {
        let revision = next.prepare_draft(&worktree, ids, text)?;
        slot.save(key, inbox, next).await?;
        PullRequestCommentDelivery::Draft { revision }
    };
    Ok(Answer::PullRequestCommentsSent { delivery })
}

enum Handoff {
    Waiting,
    Delivered,
    Draft(String),
}

/// Check the live listing and screen just before any handoff. Unlike a
/// user's answer, a feedback delivery may only go to an idle prompt.
async fn dispatch(
    watched: &Watched,
    key: &PullKey,
    slot: &Slot,
    inbox: &mut Inbox,
    index: usize,
    delayed: bool,
) -> Result<Handoff, String> {
    let queued = inbox.queued[index].clone();
    if !inbox.open() || lock(&slot.status).closed {
        return Ok(Handoff::Waiting);
    }
    let listed = watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.id == queued.session)
        .cloned();
    if listed.as_ref().is_some_and(|s| {
        destination::writable(s)
            && (!crate::bots::accepts_external_prompt(&s.state) || crate::replies::awaits(&s.id))
    }) {
        return Ok(Handoff::Waiting);
    }
    if delayed && queued.ids.iter().any(|id| id.starts_with("ci:")) {
        slot.refresh(watched, key, inbox, Some(Instant::now()))
            .await?;
        if slot.unavailable(inbox).is_some() || inbox.queued.get(index) != Some(&queued) {
            return Ok(Handoff::Waiting);
        }
    }
    let head = inbox.head.as_ref().ok_or("Missing pull request head")?;
    let mut delivery = watched.pull_request_comments().delivery.lock().await;
    delivery.retain(|_, at| at.elapsed() < CHECKS);
    if delivery.contains_key(&queued.session) {
        return Ok(Handoff::Waiting);
    }
    let daemon = crate::daemon::daemon();
    let live = daemon.sessions().await.map_err(|e| e.to_string())?;
    let session = crate::sessions::agents(&live).find(|s| s.id == queued.session);
    let preferred = preferred(key).await?;
    let mut next = inbox.clone();
    let Some(session) = session.filter(|session| {
        destination::writable(session) && session.cwd.starts_with(&queued.worktree)
    }) else {
        // The durable queue still holds the unsent message.
        let Ok((worktree, _)) = match_checkout(watched, key, head).await else {
            return Ok(Handoff::Waiting);
        };
        let revision = next.prepare_draft(&worktree, queued.ids, queued.text)?;
        next.queued.remove(index);
        slot.save(key, inbox, next).await?;
        return Ok(Handoff::Draft(revision));
    };
    if !crate::bots::accepts_external_prompt(&session.state)
        || !destination::verify(&queued.worktree, head, &preferred).await
    {
        return Ok(Handoff::Waiting);
    }
    let id = crate::sessions::id_of(&session.id).ok_or("The feedback session has an invalid id")?;
    let adapter = tsumugi_agents::adapter(session.agent);
    let screen = daemon.visible(id).await.map_err(|e| e.to_string())?;
    if adapter.dialog_open(&screen)
        || !adapter
            .screen_state(&screen)
            .as_ref()
            .is_some_and(crate::bots::accepts_external_prompt)
    {
        return Ok(Handoff::Waiting);
    }
    let original = inbox.clone();
    let queued = next.take_queued(index);
    slot.save(key, inbox, next).await?;
    if lock(&slot.status).closed {
        slot.save(key, inbox, original).await?;
        return Ok(Handoff::Waiting);
    }
    delivery.insert(session.id.clone(), Instant::now());
    match crate::asks::submit_feedback_prompt(
        &session.id,
        session.agent,
        &queued.text,
        &queued.worktree,
    )
    .await
    {
        Ok(Answer::Done) => {
            let mut next = inbox.clone();
            next.delivered(&queued.ids);
            slot.save(key, inbox, next).await?;
            Ok(Handoff::Delivered)
        }
        Err(_) => {
            // A refusal from submit_prompt precedes any terminal input.
            slot.save(key, inbox, original).await?;
            Ok(Handoff::Waiting)
        }
        Ok(_) => {
            let text = format!(
                "Feedback handoff for {} #{} could not be confirmed",
                key.repository, key.number
            );
            for window in watched.host().windows() {
                watched.tell(
                    window,
                    tsumugi_protocol::Event::Told(tsumugi_protocol::Told::Failure {
                        text: text.clone(),
                    }),
                );
            }
            Err(text)
        }
    }
}

pub(crate) async fn start_from_draft(
    watched: &Watched,
    claim: PullRequestCommentsDraftClaim,
    worktree: PathBuf,
    start: impl Future<Output = Result<Answer, String>>,
) -> Result<Answer, String> {
    let requested = Instant::now();
    let key = github::checked_pull_key(&claim.pull.repository, claim.pull.number)?;
    let watch = watched.pull_request_comments();
    let slot = watch
        .find(watched, &key)
        .ok_or("The work host does not follow this pull request")?;
    let mut held = slot.inbox.lock().await;
    let inbox = slot.load(&key, &mut held).await?;
    let refreshed = slot.refresh(watched, &key, inbox, Some(requested)).await;
    watch.publish(watched);
    refreshed?;
    if let Some(reason) = slot.unavailable(inbox) {
        return Err(reason);
    }
    let draft = inbox
        .draft
        .as_ref()
        .filter(|draft| {
            !draft.claimed
                && draft.view.revision == claim.revision
                && draft.view.worktree == worktree
        })
        .ok_or("The pull request draft changed or was already used. Open the draft again")?;
    let head = inbox
        .head
        .as_ref()
        .ok_or("The work host has no pull request reading yet")?;
    let (path, _preferred) = match_checkout(watched, &key, head).await?;
    if path != worktree {
        return Err("The draft's worktree no longer holds the pull request's head branch".into());
    }
    let ids = draft.ids.clone();
    let mut claimed = inbox.clone();
    claimed
        .draft
        .as_mut()
        .expect("the checked draft exists")
        .claimed = true;
    slot.save(&key, inbox, claimed).await?;
    let result = start.await;
    let mut next = inbox.clone();
    match &result {
        Ok(Answer::Session { .. }) => {
            next.draft = None;
            next.delivered(&ids);
        }
        Ok(Answer::Unconfirmed { .. }) => {
            watch.publish(watched);
            return result;
        }
        _ => {
            next.draft
                .as_mut()
                .expect("the claimed draft exists")
                .claimed = false
        }
    }
    if let Err(error) = slot.save(&key, inbox, next).await {
        watch.publish(watched);
        if matches!(result, Ok(Answer::Session { .. })) {
            return Ok(Answer::Unconfirmed {
                text: format!(
                    "The session started but its feedback draft could not be cleared: {error}"
                ),
            });
        }
        return Err(error);
    }
    watch.publish(watched);
    result
}

pub(crate) async fn watch(watched: Watched) {
    let watch = watched.pull_request_comments();
    let mut discovery = Discovery::default();
    loop {
        discovery.look(&watched, watch).await;
        let mut tracked = links(&watched);
        for (key, head) in &lock(&watch.inventory).pulls {
            tracked
                .entry(key.clone())
                .or_insert_with(|| head.pull.clone());
        }
        let keys: BTreeSet<_> = tracked.keys().cloned().collect();
        for (key, link) in tracked {
            watch.slot(&key, &link);
        }
        let slots: Vec<_> = {
            let mut slots = lock(&watch.slots);
            slots.retain(|key, slot| keys.contains(key) || Arc::strong_count(slot) > 1);
            slots
                .iter()
                .filter(|(key, _)| keys.contains(*key))
                .map(|(key, slot)| (key.clone(), slot.clone()))
                .collect()
        };
        let now = Instant::now();
        let due = slots
            .iter()
            .filter_map(|(key, slot)| {
                let status = lock(&slot.status);
                (status.due(now) && slot.inbox.try_lock().is_ok()).then_some((status.due, key))
            })
            .min_by_key(|(at, _)| *at)
            .map(|(_, key)| key);
        for (key, slot) in &slots {
            let poll = Some(key) == due;
            let work = {
                let status = lock(&slot.status);
                !status.closed && status.work
            };
            if (poll || work)
                && let Ok(mut held) = slot.inbox.try_lock()
                && let Err(error) = service(&watched, key, slot, &mut held, poll).await
            {
                tracing::debug!(%error, repository = %key.repository, number = key.number, "Cannot advance pull request feedback");
            }
        }
        watch.publish(&watched);
        tokio::select! {
            _ = tokio::time::sleep(CHECKS) => {}
            _ = watch.changed.notified() => {}
        }
    }
}

async fn service(
    watched: &Watched,
    key: &PullKey,
    slot: &Slot,
    cache: &mut Option<Inbox>,
    poll: bool,
) -> Result<(), String> {
    let inbox = slot.load(key, cache).await?;
    if poll {
        slot.refresh(watched, key, inbox, None).await?;
    }
    if slot.unavailable(inbox).is_some() || !inbox.open() {
        return Ok(());
    }
    if poll && crate::triggers::any(watched) {
        let preferred = preferred(key).await?;
        let checkouts = lock(&watched.pull_request_comments().inventory)
            .checkouts
            .clone();
        crate::triggers::notice(watched, key, inbox, &preferred, &checkouts);
    }
    let automatic = inbox.automatic();
    if !automatic.is_empty() {
        let preferred = preferred(key).await?;
        let head = inbox
            .head
            .as_ref()
            .expect("an open pull request has a head");
        let path = {
            let inv = lock(&watched.pull_request_comments().inventory);
            destination::choose(head, &inv.checkouts, &preferred)
                .map(|checkout| checkout.tree.path.clone())
        };
        if let Ok(path) = path
            && destination::verify(&path, head, &preferred).await
        {
            if let Answer::Unconfirmed { text } =
                accept(watched, key, slot, inbox, automatic, path).await?
            {
                return Err(text);
            }
            return Ok(());
        }
    }
    if !inbox.queued.is_empty() {
        dispatch(watched, key, slot, inbox, 0, true).await?;
    }
    Ok(())
}

#[derive(Default)]
struct Discovery {
    trees: Vec<Worktree>,
    read_at: Option<Instant>,
    due: BTreeMap<String, (Instant, u32)>,
}

impl Discovery {
    async fn look(&mut self, watched: &Watched, watch: &Watch) {
        let trees = known_trees(watched);
        let now = Instant::now();
        if self.trees != trees
            || self
                .read_at
                .is_none_or(|at| now.duration_since(at) >= GIT_INTERVAL)
        {
            self.trees.clone_from(&trees);
            self.read_at = Some(now);
            let checkouts = destination::checkouts(trees).await;
            lock(&watch.inventory).checkouts = checkouts;
        }
        let bases = {
            let mut inv = lock(&watch.inventory);
            let Inventory { checkouts, pulls } = &mut *inv;
            pulls.retain(|_, head| checkouts.iter().any(|checkout| checkout.matches(head)));
            checkouts
                .iter()
                .flat_map(Checkout::bases)
                .collect::<BTreeSet<_>>()
        };
        self.due.retain(|repository, _| bases.contains(repository));
        for repository in bases {
            self.due.entry(repository).or_insert((now, 0));
        }
        let Some((repository, (due, failures))) =
            self.due.iter_mut().min_by_key(|(_, (due, _))| *due)
        else {
            return;
        };
        if *due > now {
            return;
        }
        let read = tokio::time::timeout(READ_TIMEOUT, github::open_comment_pulls(repository)).await;
        if let Ok(Ok(pulls)) = read {
            *failures = 0;
            *due = Instant::now() + INTERVAL;
            let mut inv = lock(&watch.inventory);
            for head in pulls {
                if inv.checkouts.iter().any(|checkout| checkout.matches(&head)) {
                    inv.pulls.insert(head.pull.key.clone(), head);
                }
            }
        } else {
            *failures = (*failures + 1).min(5);
            *due = Instant::now() + retry_delay(*failures);
        }
    }
}

pub(crate) async fn refresh_hint(
    watched: &Watched,
    project: String,
    bot: String,
    pull: PullKey,
) -> Result<Answer, String> {
    let key = github::checked_pull_key(&pull.repository, pull.number)?;
    let checked_project = project.clone();
    with_store(&root(), move |store| {
        use crate::delegation::{Code, Error};

        let found = store.project(&checked_project)?;
        if found.archived {
            return Err(Error::new(
                Code::Refused,
                "The review bridge's project is archived",
            ));
        }
        if store.bot(&bot)?.project != checked_project {
            return Err(Error::new(
                Code::Refused,
                "The review bridge's bot is not in that project",
            ));
        }
        Ok(())
    })
    .await
    .map_err(|error| error.message)?;
    let watch = watched.pull_request_comments();
    if watch.find(watched, &key).is_none() {
        return Ok(Answer::Done);
    }
    let (head, checkouts) = {
        let inventory = lock(&watch.inventory);
        (
            inventory.pulls.get(&key).cloned(),
            inventory.checkouts.clone(),
        )
    };
    if destination::projects(watched, &key, head.as_ref(), &[], &checkouts).contains(&project) {
        watch.hint(watched, &key);
    }
    Ok(Answer::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_inbox_is_published_once_even_when_emptied() {
        let watched = Watched::new(Arc::default(), Arc::new(|_, _| {}));
        let watch = watched.pull_request_comments();
        assert!(watch.publish(&watched));
        assert!(!watch.publish(&watched));

        let pull = LinkedPull {
            key: github::checked_pull_key("o/r", 8).unwrap(),
            title: "Review".into(),
            url: "https://github.com/o/r/pull/8".into(),
            stage: Some(PullStage::Open),
            stale: false,
        };
        let slot = watch.slot(&pull.key, &pull);
        lock(&slot.status).summary = Some(PullRequestCommentSummary {
            pull,
            failed_checks: Vec::new(),
            pending: 1,
            latest: 1,
            draft_ready: false,
        });
        assert!(watch.publish(&watched));
        assert!(!watch.publish(&watched));
        lock(&slot.status).summary = None;
        assert!(watch.publish(&watched));
        assert!(!watch.publish(&watched));
    }

    #[tokio::test]
    async fn a_pull_request_draft_survives_failure_and_competing_starts_use_it_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tsumugi_model::{Tree, WorkspaceNode, WorktreeNode};
        use tsumugi_protocol::{Listed, TreeChange};

        let dir = tempfile::tempdir().unwrap();
        let checkout = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();
        let git = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .current_dir(&checkout)
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init", "-b", "topic"]);
        git(&["remote", "add", "origin", "https://github.com/o/r.git"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "Branch",
        ]);
        let worktree = Worktree {
            path: checkout.clone(),
            repo: checkout.clone(),
            branch: Some("topic".into()),
        };
        let tree = Tree {
            workspaces: vec![WorkspaceNode {
                root: checkout.clone(),
                name: "checkout".into(),
                git: true,
                scratch: false,
                branch: Some("topic".into()),
                worktrees: vec![WorktreeNode {
                    worktree,
                    sessions: Vec::new(),
                    terminals: Vec::new(),
                }],
            }],
        };
        let pull = LinkedPull {
            key: github::checked_pull_key("o/r", 8).unwrap(),
            title: "Review".into(),
            url: "https://github.com/o/r/pull/8".into(),
            stage: Some(PullStage::Open),
            stale: false,
        };
        let host = Arc::new(Mutex::new(crate::work::Host::default()));
        let watched = Watched::new(host, Arc::new(|_, _| {}));
        watched.record([
            TreeChange::Listed {
                listed: Box::new(Listed {
                    tree,
                    ..Default::default()
                }),
            },
            TreeChange::LinkedPulls {
                issues: BTreeMap::from([("issue".into(), vec![pull.clone()])]),
            },
        ]);
        let context = Arc::new(crate::environment::Environment {
            id: "feedback-test".into(),
            root: dir.path().join("scope"),
            models: Default::default(),
            settings: Default::default(),
        });
        crate::environment::run(Some(context), async {
            let slot = watched.pull_request_comments().slot(&pull.key, &pull);
            let mut inbox = Inbox::default();
            inbox.head = Some(PullCommentHead {
                pull: pull.clone(),
                state: PullState::Open,
                head_repository: Some("o/r".into()),
                head_branch: "topic".into(),
                base_branch: "main".into(),
                head_commit: "commit".into(),
            });
            let revision = inbox
                .prepare_draft(&checkout, Vec::new(), "Feedback".into())
                .unwrap();
            // The persisted feedback is fresh for both asks. No subprocess
            // needs to contact GitHub to exercise the competing claims.
            {
                let mut status = lock(&slot.status);
                let fresh = Instant::now() + Duration::from_secs(10);
                status.read_at = Some(fresh);
                status.due = fresh;
            }
            *slot.inbox.lock().await = Some(inbox);
            let claim = PullRequestCommentsDraftClaim {
                pull: pull.key,
                revision,
            };
            let failed = start_from_draft(&watched, claim.clone(), checkout.clone(), async {
                Err("definite start failure".into())
            })
            .await;
            assert_eq!(failed, Err("definite start failure".into()));

            let starts = AtomicUsize::new(0);
            let launch = || async {
                starts.fetch_add(1, Ordering::Relaxed);
                Ok(Answer::Session {
                    id: "started".into(),
                })
            };
            let (a, b) = tokio::join!(
                start_from_draft(&watched, claim.clone(), checkout.clone(), launch()),
                start_from_draft(&watched, claim, checkout, launch()),
            );
            assert_eq!(starts.load(Ordering::Relaxed), 1);
            assert!(a.is_ok() ^ b.is_ok());
        })
        .await;
    }

    #[test]
    fn a_review_hint_joins_a_backoff_and_a_closed_pull_waits_for_a_hint_or_reopening() {
        let key = github::checked_pull_key("o/r", 12).unwrap();
        let pull = LinkedPull {
            key,
            title: "Change".into(),
            url: "https://github.com/o/r/pull/12".into(),
            stage: Some(PullStage::Draft),
            stale: false,
        };
        let slot = Slot::new(&pull);
        let mut status = lock(&slot.status);
        assert!(status.due(Instant::now()));
        status.failed("rate limit".into());
        status.hinted = true;
        assert!(!status.due(Instant::now()));
        assert!(status.due(status.due));
        status.failures = 0;
        status.hinted = false;
        status.stage(Some(PullStage::Merged));
        assert!(!status.due(status.due));
        status.stage(Some(PullStage::Open));
        assert!(status.due(Instant::now()));
    }
}
