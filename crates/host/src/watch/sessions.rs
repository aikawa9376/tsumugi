//! The sessions and terminals there are, placed by what git says of where
//! each runs, listed every two seconds or as soon as a window asks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tsumugi_agents::Followed;
use tsumugi_model::{Session, State, TerminalSession, Tree, Wait, Worktree, build};
use tsumugi_protocol::{Listed, TreeChange};
use tsumugi_term::Daemon;

use super::Watched;
use super::repository::Snapshot;
use crate::sessions::{self, Kept};
use crate::work::Seen;

/// How long what git said about a worktree is trusted before asking again.
const WORKTREE_TTL: Duration = Duration::from_secs(5);

fn track_work(starts: &mut HashMap<String, u64>, sessions: &mut [Session], now: u64) {
    let previous = std::mem::take(starts);
    for session in sessions {
        session.working_since_ms = (session.rest.is_none()
            && matches!(session.state, State::Working | State::Background))
        .then(|| {
            let since = previous.get(&session.id).copied().unwrap_or(now);
            starts.insert(session.id.clone(), since);
            since
        });
    }
}

fn turn_error(messages: &[tsumugi_model::conversation::Message]) -> Option<String> {
    messages
        .last()
        .filter(|m| m.turn_error && !m.text.trim().is_empty())
        .map(|m| tsumugi_model::conversation::runs::error_preview(&m.text))
}

fn needs_error(s: &Session) -> bool {
    s.state == State::Failed
        && s.status_message
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
}

pub(super) async fn watch(mut watched: Watched) {
    let mut published = None;
    let mut previous_live = None;
    let mut workspaces = crate::workspaces::Cached::default();
    let mut members = Arc::<[PathBuf]>::default();
    let mut previews = HashMap::new();
    let mut starts = HashMap::new();
    let daemon = crate::daemon::daemon();
    // What git said of each directory a session runs in, and of each
    // repository's worktrees, with when it said it.
    let mut cache = HashMap::new();
    let mut claude = Listings::new();
    let mut lists: HashMap<PathBuf, (Instant, Vec<Worktree>)> = HashMap::new();
    let mut ran = Ran::default();
    let mut turns = crate::turn_snapshots::Observed::default();
    let mut syncs = crate::syncs::Checks::default();
    let mut reports = crate::reports::Reports::default();
    let mut leaders = crate::triggers::Quiet::default();
    let mut quiet = crate::hibernation::Quiet::default();
    let mut failures = crate::catch_up::Failures::default();
    let mut notices = crate::notices::Kept::open(&crate::paths::instance_state());
    loop {
        // Due before the terminal host is asked, so that a time is settled
        // even while the sessions cannot be listed.
        if let Err(error) = crate::schedules::tick(&watched, tsumugi_model::time::now_ms()).await {
            tracing::warn!(%error, "cannot run the schedules");
        }
        let requests = crate::approvals::secret_requests();
        match read_cached(&daemon, &watched.inputs(), &mut claude).await {
            Ok((mut sessions, terminals)) => {
                crate::delegation::store::follow_consults(&mut sessions);
                let active: Vec<_> = sessions
                    .iter()
                    .filter(|s| s.rest.is_none())
                    .filter_map(|s| s.delegation)
                    .collect();
                crate::delegation::service::mirroring::keep_only(&active);
                let records: Vec<_> = sessions.iter().filter_map(|s| s.delegation).collect();
                crate::programs::keep_only(&records);
                crate::approvals::withdraw_ended(requests, &sessions);
                let mut current = HashMap::new();
                for s in sessions.iter_mut().filter(|s| needs_error(s)) {
                    let Some(mut reader) = super::conversation::reader_of(s).await else {
                        continue;
                    };
                    let stamp = reader.stamp();
                    let key = (s.id.clone(), s.session_id.clone(), stamp);
                    let preview = match previews.remove(&key) {
                        Some(previous) => previous,
                        None => crate::environment::spawn_blocking(move || {
                            reader.read();
                            turn_error(&reader.messages())
                        })
                        .await
                        .ok()
                        .flatten(),
                    };
                    s.status_message = preview.clone();
                    if stamp.is_some() || preview.is_some() {
                        current.insert(key, preview);
                    }
                }
                previews = current;
                turns.look(&sessions).await;
                let issue_dirs =
                    match crate::local_issues::advance(&watched, &mut sessions, &mut leaders).await
                    {
                        Ok(dirs) => dirs,
                        Err(error) => {
                            tracing::warn!(%error, "cannot process local issues");
                            Vec::new()
                        }
                    };
                crate::hibernation::tick(&watched, &mut quiet, &sessions).await;
                let budgets = match crate::delegation::app::follow_workers(&sessions).await {
                    Ok(budgets) => {
                        watched.set_budgets(budgets.clone());
                        budgets
                    }
                    Err(error) => {
                        tracing::warn!(%error, "cannot tell supervisors how their workers stand");
                        watched.budgets()
                    }
                };
                crate::queue::tick(&sessions);
                crate::bots::tidy::settle(&watched, &sessions).await;
                crate::bots::chat::follow(&watched, &sessions).await;
                if let Err(error) = crate::schedules::wake(&watched, &sessions).await {
                    tracing::warn!(%error, "cannot wake the sessions schedules tick");
                }
                if let Err(error) = crate::syncs::tick(&watched, &mut syncs).await {
                    tracing::warn!(%error, "cannot follow the synced worktrees");
                }
                if let Err(error) = reports.follow(&sessions).await {
                    tracing::warn!(%error, "cannot keep what scheduled runs reported");
                }
                published = publish(&watched, published, &mut members).await;
                let roots = members.clone();
                let loaded = crate::environment::spawn_blocking(move || {
                    let kept = workspaces.directories(&crate::paths::instance_state(), &roots);
                    (workspaces, kept)
                })
                .await;
                let (cache_after_read, result) =
                    loaded.unwrap_or_else(|error| (Default::default(), Err(error.to_string())));
                workspaces = cache_after_read;
                let mut kept = result.unwrap_or_else(|error| {
                    tracing::warn!(%error, "cannot read the workspaces the tree keeps");
                    Vec::new()
                });
                kept.extend(issue_dirs.into_iter().filter(|dir| dir.is_dir()));
                kept.sort();
                kept.dedup();
                let found = inspect(&sessions, &terminals, &kept, &mut cache).await;
                let scratch = crate::paths::scratch_dir();
                super::budget::show(&mut sessions, budgets);
                let observed_at = tsumugi_model::time::now_ms();
                track_work(&mut starts, &mut sessions, observed_at);
                let _publish = crate::replies::PUBLISH.lock().await;
                let replies = crate::replies::look(&sessions).await;
                let attention = super::auto_nudge::tick(&mut sessions, observed_at).await;
                let tree = |listed: &[Worktree]| {
                    build(&sessions, &terminals, &found, listed, &kept, Some(&scratch))
                };
                // Looked at only while the sessions can be listed, so a
                // listing that fails is not read as every session gone and
                // back.
                let current = tree(&[]);
                notices.look_with_attention(&current, observed_at, &attention);
                failures.look(&current, observed_at);

                let live: std::collections::BTreeSet<_> =
                    sessions.iter().map(|s| s.id.clone()).collect();
                if previous_live.as_ref() != Some(&live) {
                    use crate::delegation::app::{root, with_store};
                    let keep = live.clone();
                    match with_store(&root(), move |store| store.retain_reply_waits(&keep)).await {
                        Ok(()) => previous_live = Some(live),
                        Err(error) => tracing::warn!(%error, "cannot prune dismissed reply waits"),
                    }
                }
                watched.record([
                    TreeChange::Notices {
                        notices: notices.list().to_vec(),
                    },
                    TreeChange::Waits {
                        waits: crate::waits::look(&sessions),
                        replies: Some(replies),
                    },
                ]);
                drop(_publish);
                let mut started = ran.started(&current, &sessions, &terminals);
                started.retain(|root| !crate::workspaces::is_temporary(root));
                if !started.is_empty()
                    && let Err(error) =
                        crate::workspaces::keep(&crate::paths::instance_state(), started)
                {
                    tracing::warn!(%error, "cannot keep the workspaces sessions started in");
                }
                // Listed all the same when the store cannot be read: what waits
                // is only offered.
                let interrupted = crate::restore::waiting(&daemon).await.unwrap_or_default();
                let listing = |listed: &[Worktree]| TreeChange::Listed {
                    listed: Box::new(Listed {
                        tree: tree(listed),
                        sessions: sessions.clone(),
                        terminals: terminals.clone(),
                        interrupted: interrupted.clone(),
                    }),
                };
                watched.record([TreeChange::Failing { error: None }]);
                // Each window lists every worktree git knows, or only those
                // where something runs, as it asks.
                watched.record_to([listing(&[])], |s| !s.tree.every_worktree);
                if every_worktree(&watched.seen()) {
                    let listed = worktrees(&found, &mut lists).await;
                    watched.record_to([listing(&listed)], |s| s.tree.every_worktree);
                } else {
                    lists.clear();
                }
                failures.save().await;
            }
            Err(error) => watched.record([TreeChange::Failing { error: Some(error) }]),
        }
        let asked = watched
            .wait_listing(Duration::from_secs(2), every_worktree)
            .await;
        // Asked for by hand: look at every worktree again too.
        if asked {
            cache.clear();
            lists.clear();
            claude.clear();
        }
    }
}

/// Whether a window lists every worktree git knows.
fn every_worktree(seen: &[Seen]) -> bool {
    seen.iter().any(|s| s.sight.tree.every_worktree)
}

struct Published {
    generation: Arc<()>,
    revision: u64,
    root: PathBuf,
    at: u64,
    next: Option<u64>,
    calendar: bool,
}

impl Published {
    fn fresh(&self, generation: &Arc<()>, revision: u64, root: &Path, now: u64) -> bool {
        Arc::ptr_eq(&self.generation, generation)
            && self.revision == revision
            && self.root == root
            && self.at <= now
            && self.next.is_none_or(|next| now < next)
    }
}

async fn publish(
    watched: &Watched,
    previous: Option<Published>,
    members: &mut Arc<[PathBuf]>,
) -> Option<Published> {
    use crate::delegation::app::{root, with_store};
    let generation = with_store(&root(), |store| store.publication_generation())
        .await
        .ok();
    let revision = watched.publication_revision();
    let root = crate::projects::projects_root();
    let now = tsumugi_model::time::now_ms();
    let fresh = previous
        .as_ref()
        .zip(generation.as_ref())
        .is_some_and(|(cache, current)| cache.fresh(current, revision, &root, now));
    let mut success = true;
    if !fresh {
        match crate::projects::publish(watched).await {
            Ok(projects) => *members = crate::projects::listed_repositories(&projects).into(),
            Err(error) => {
                *members = Arc::default();
                tracing::warn!(%error, "cannot read the projects");
                success = false;
            }
        }
        if let Err(error) = crate::resources::publish(watched).await {
            tracing::warn!(%error, "cannot read the resources projects keep");
            success = false;
        }
        if let Err(error) = crate::layout_templates::publish(watched).await {
            tracing::warn!(%error, "cannot read saved layouts");
            success = false;
        }
        if let Err(error) = crate::saved_commands::publish(watched).await {
            tracing::warn!(%error, "cannot read the commands projects keep");
            success = false;
        }
        if let Err(error) = crate::checkpoints::publish(watched).await {
            tracing::warn!(%error, "cannot read what worktrees say of their work");
            success = false;
        }
    }
    if fresh && previous.as_ref().is_some_and(|cache| !cache.calendar) {
        return previous;
    }
    let now = tsumugi_model::time::now_ms();
    if let Err(error) = crate::schedules::publish_at(watched, now).await {
        tracing::warn!(%error, "cannot read the schedules");
        return None;
    }
    let host = watched.host();
    // Another publisher may have read older rows before our generation
    // check and recorded them afterwards. Trust only our own publications.
    let expected = revision.wrapping_add(if fresh { 1 } else { 5 });
    if !success || watched.publication_revision() != expected {
        return None;
    }
    // Calendar schedules consult the system time zone database. An interval
    // depends only on the clock until its next occurrence.
    let mut enabled = host.work().tree().schedules.iter().filter(|s| s.enabled);
    let next = enabled.clone().filter_map(|s| s.next_ms).min();
    let calendar = enabled
        .any(|s| s.next_ms.is_none() || !matches!(s.cadence, tsumugi_model::Cadence::Every { .. }));
    Some(Published {
        generation: generation?,
        revision: expected,
        root,
        at: now,
        next,
        calendar,
    })
}

/// The sessions and terminals already seen running, by their ids.
#[derive(Debug, Default)]
struct Ran {
    sessions: HashSet<String>,
    terminals: HashSet<u128>,
}

impl Ran {
    /// The workspaces in `tree` that a session or terminal not seen running
    /// before runs in, to be kept once it ends. One seen before is passed
    /// over, so a workspace taken out of the tree while it ran stays out.
    fn started(
        &mut self,
        tree: &Tree,
        sessions: &[Session],
        terminals: &[TerminalSession],
    ) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = sessions
            .iter()
            .filter(|s| !self.sessions.contains(&s.id))
            .filter_map(|s| tree.find(&s.id).map(|(ws, _, _)| ws.root.clone()))
            .chain(
                terminals
                    .iter()
                    .filter(|t| !self.terminals.contains(&t.id))
                    .filter_map(|t| tree.terminal(t.id).map(|(ws, _, _)| ws.root.clone())),
            )
            .collect();
        roots.sort();
        roots.dedup();
        self.sessions = sessions.iter().map(|s| s.id.clone()).collect();
        self.terminals = terminals.iter().map(|t| t.id).collect();
        roots
    }
}

struct Inspection {
    snapshot: Snapshot,
    worktree: Option<Worktree>,
}

async fn inspect(
    sessions: &[Session],
    terminals: &[TerminalSession],
    kept: &[PathBuf],
    cache: &mut HashMap<PathBuf, Inspection>,
) -> HashMap<PathBuf, Option<Worktree>> {
    let dirs: HashSet<_> = sessions
        .iter()
        .map(|s| &s.cwd)
        .chain(terminals.iter().map(|s| &s.cwd))
        .chain(kept)
        .collect();
    cache.retain(|dir, _| dirs.contains(dir));
    let mut asking = tokio::task::JoinSet::new();
    for dir in dirs {
        let snapshot = Snapshot::new(dir, Instant::now());
        if cache
            .get(dir)
            .is_some_and(|last| last.snapshot.fresh(&snapshot, false))
        {
            continue;
        }
        let dir = dir.clone();
        asking.spawn(async move {
            let worktree = tsumugi_vcs::inspect(&dir).await;
            (dir, Inspection { snapshot, worktree })
        });
    }
    while let Some(answered) = asking.join_next().await {
        if let Ok((dir, inspection)) = answered {
            cache.insert(dir, inspection);
        }
    }
    cache
        .iter()
        .map(|(dir, last)| (dir.clone(), last.worktree.clone()))
        .collect()
}

/// Every worktree git knows of each repository `found` names, those where
/// nothing runs too.
async fn worktrees(
    found: &HashMap<PathBuf, Option<Worktree>>,
    lists: &mut HashMap<PathBuf, (Instant, Vec<Worktree>)>,
) -> Vec<Worktree> {
    let mut repos: Vec<PathBuf> = found.values().flatten().map(|w| w.repo.clone()).collect();
    repos.sort();
    repos.dedup();
    lists.retain(|repo, _| repos.binary_search(repo).is_ok());
    // Asked all at once, as the directories are.
    let mut asking = tokio::task::JoinSet::new();
    for repo in repos.iter().filter(|r| {
        lists
            .get(*r)
            .is_none_or(|(at, _)| at.elapsed() > WORKTREE_TTL)
    }) {
        let repo = repo.clone();
        asking.spawn(async move {
            let ws = tsumugi_vcs::git::worktrees(&repo).await.unwrap_or_default();
            (repo, ws)
        });
    }
    while let Some(answered) = asking.join_next().await {
        if let Ok((repo, ws)) = answered {
            lists.insert(repo, (Instant::now(), ws));
        }
    }
    repos
        .iter()
        .filter_map(|repo| lists.get(repo))
        .flat_map(|(_, ws)| ws.iter().cloned())
        .collect()
}

/// Every session to list, those the daemon runs for tsumugi, with the
/// terminals.
pub async fn read_sessions(
    daemon: &Daemon,
    inputs: &BTreeMap<u128, u64>,
) -> Result<(Vec<Session>, Vec<TerminalSession>), String> {
    read_cached(daemon, inputs, &mut Listings::new()).await
}

type Listings = HashMap<
    (tsumugi_model::profile::ProfileId, Option<PathBuf>),
    tsumugi_agents::claude::ListingCache,
>;

async fn read_cached(
    daemon: &Daemon,
    inputs: &BTreeMap<u128, u64>,
    claude: &mut Listings,
) -> Result<(Vec<Session>, Vec<TerminalSession>), String> {
    let kept = daemon.sessions().await.map_err(|e| e.to_string())?;
    let (mut own, mut kept_shells) = (Vec::new(), Vec::new());
    let mut learned = Vec::new();
    for s in kept.iter().filter(|s| crate::environment::owns(&s.tags)) {
        match sessions::read(s) {
            Some(Kept::Agent(mut c)) => {
                if sessions::earlier_connection(s).is_some()
                    && let Some(record) = c.delegation
                    && let Ok(Some(Some(home))) =
                        crate::delegation::app::home_of(&crate::delegation::app::root(), record)
                            .await
                {
                    // Named on the session from now on, as its record has it.
                    learned.push((s.id, sessions::HOME, home.to_string_lossy().into_owned()));
                    c.home = Some(home);
                }
                if let Some(at) = inputs.get(&s.id)
                    && let Some(tag) = sessions::note_input(&mut c, *at)
                {
                    learned.push(tag);
                }
                let adapter = tsumugi_agents::adapter(c.agent);
                if let Some(title) = &s.title
                    && let Some(tag) = sessions::follow_title(&mut c, title)
                {
                    learned.push(tag);
                }
                let reported = s.status.is_some();
                let screen = match !reported || reads_screen(&c.state) {
                    true => tokio::time::timeout(Duration::from_millis(300), daemon.visible(s.id))
                        .await
                        .ok()
                        .and_then(Result::ok),
                    false => None,
                };
                let state = match reported {
                    true => {
                        super::hold::settled(s.id, None);
                        let (seen, dialog) = match screen.as_ref() {
                            Some(screen) => {
                                (adapter.screen_state(screen), adapter.dialog_open(screen))
                            }
                            None => (None, false),
                        };
                        // What the agent's hook told stands as the report.
                        let hooked = crate::hooked::adjust(&c.id, &c.state, seen.as_ref());
                        if let Some(hooked) = &hooked {
                            note_late(&c, hooked);
                        }
                        let reported = hooked.map_or_else(|| c.state.clone(), |h| h.state);
                        let followed = match reads_screen(&reported) {
                            true => super::behind::follow(s.id, &c).await,
                            false => Followed::default(),
                        };
                        let lost = super::stuck::report_lost(
                            s.id,
                            &reported,
                            seen.as_ref(),
                            dialog || followed.asking,
                        );
                        standing(&reported, seen, lost, followed)
                            .map(|(state, _)| state)
                            .or((reported != c.state).then_some(reported))
                    }
                    false => super::hold::settled(
                        s.id,
                        screen.map(|screen| adapter.judge_state(&screen)).as_ref(),
                    )
                    .map(|read| {
                        // A hook says it ahead of the screen being read so.
                        match crate::hooked::adjust(&c.id, &read, Some(&read)) {
                            Some(hooked) => {
                                note_late(&c, &hooked);
                                hooked.state
                            }
                            None => read,
                        }
                    }),
                };
                apply_standing(&mut c, crate::delegation::awaiting::waits(s.id), state);
                // Named as the settings it started with call its profile,
                // which the settings now may hold no more.
                let mut started_with = String::new();
                if let Ok(context) = crate::programs::of_session(&c).await {
                    c.profile_name = context.profile_name;
                    started_with = context.options.model().to_owned();
                }
                c.model = super::models::of(&c.id, &started_with);
                own.push(c);
            }
            Some(Kept::Terminal(sh)) => kept_shells.push(sh),
            None => {}
        }
    }
    let ids: Vec<u128> = kept.iter().map(|s| s.id).collect();
    super::hold::keep_only(&ids);
    crate::hooked::keep_only(
        &ids.iter()
            .map(|id| tsumugi_model::daemon::hex(*id))
            .collect::<Vec<_>>(),
    );
    super::behind::keep_only(&ids);
    super::stuck::keep_only(&ids);
    // Without Claude Code, or with a listing it cannot give, nothing is
    // learned; the sessions are listed all the same.
    // Each login lists the sessions running in it alone, so each is asked as
    // a session of it was started and read against those.
    let mut previous = std::mem::take(claude);
    for (agent, home, context) in
        logins_of(
            &own,
            |s| async move { crate::programs::of_session(&s).await },
        )
        .await
    {
        let adapter = tsumugi_agents::adapter(agent);
        let listed = if agent == tsumugi_model::Agent::Claude {
            let key = (context.profile.clone(), context.home.clone());
            let mut cache = previous.remove(&key).unwrap_or_default();
            let result = cache.list(&context).await.unwrap_or_default();
            claude.insert(key, cache);
            result
        } else {
            adapter.list_sessions(context).await.unwrap_or_default()
        };
        let ours = |s: &Session| s.agent == agent && s.home == home;
        let mut these: Vec<Session> = own.iter().filter(|s| ours(s)).cloned().collect();
        let tags = adapter.follow(&mut these, listed);
        learned.extend(tags.into_iter().map(sessions::learned_tag));
        let mut followed = these.into_iter();
        for s in own.iter_mut().filter(|s| ours(s)) {
            if let Some(next) = followed.next() {
                *s = next;
            }
        }
    }
    // Kept on the session, so a window opened later follows it too; one not
    // kept is learned again on the next read.
    for (id, key, value) in learned {
        let held = kept
            .iter()
            .find(|s| s.id == id)
            .map(|s| tsumugi_term::tags::holding(&s.tags, key))
            .unwrap_or_default();
        let _ = daemon
            .tag(id, tsumugi_term::tags::tagged(key, &value), held)
            .await;
    }
    // Listed after what runs is read, which they take no part in: no program
    // of theirs runs to report, show a screen or hold a conversation open.
    own.extend(resting_sessions().await);
    super::models::keep_only(&own.iter().map(|s| s.id.clone()).collect::<Vec<_>>());
    Ok((own, kept_shells))
}

/// Says in the log that the hook of `session`'s agent told its turn ended long
/// ago and its program has not reported so.
fn note_late(session: &Session, hooked: &crate::hooked::Hooked) {
    if let Some(late) = hooked.late {
        tracing::warn!(
            session = %session.name,
            id = %session.id,
            seconds = late.as_secs(),
            "its agent's hook told the turn ended, but the program still reports it working",
        );
    }
}

/// The sessions whose program exited on its own, which stay listed to be
/// restarted; none while their records cannot be read.
async fn resting_sessions() -> Vec<Session> {
    let root = crate::delegation::app::root();
    let records = match crate::delegation::app::with_store(&root, |store| store.rested()).await {
        Ok(records) => records,
        Err(error) => {
            tracing::warn!(%error, "cannot read the sessions that exited");
            return Vec::new();
        }
    };
    let mut resting = crate::restore::resting(&records);
    for session in &mut resting {
        if let Ok(context) = crate::programs::of_session(session).await {
            session.profile_name = context.profile_name;
            session.model = super::models::of(&session.id, context.options.model());
        }
    }
    resting
}

/// Apply a judged `state` to `c`, then restore any wait the work host holds
/// on its behalf (`wait` tool calls and connector proxy approvals).
fn apply_standing(c: &mut Session, waits: bool, state: Option<State>) {
    if let Some(state) = state {
        c.state = state;
        // What the program said went with the report set aside.
        if c.state != State::Failed {
            c.status_message = None;
        }
    }
    c.state = crate::delegation::awaiting::standing(std::mem::take(&mut c.state), waits);
    // A connector's proxy asked the user something and waits, which
    // its agent's program reports as work in a tool call.
    c.state = crate::approvals::standing(std::mem::take(&mut c.state), &c.id);
}

/// Whether the screen of a session whose program reports `reported` is read
/// for what the report may not tell, as [`past_report`] takes it.
pub(crate) fn reads_past(reported: &State) -> bool {
    matches!(reported, State::Working | State::Done | State::Idle)
}

/// Whether the screen and transcript of a session whose program reports
/// `reported` are read: where [`reads_past`] reads past the report, or
/// under a wait whose end may never have been reported.
pub(crate) fn reads_screen(reported: &State) -> bool {
    reads_past(reported) || matches!(reported, State::Waiting(_))
}

/// Why a session stands otherwise than its program reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overrule {
    /// Its screen shows what the report does not tell.
    Screen,
    /// Its screen has contradicted a report of working or waiting for so
    /// long that the report that ended it is taken as lost.
    Lost(Duration),
    /// Its transcript tells of a subagent it started still running.
    Transcript,
}

/// How a session whose program reports `reported` stands, and why, when it
/// stands otherwise: its screen reads as `seen`, has contradicted a report
/// of working or waiting for `lost` once the report is taken as lost, and
/// its transcript tells `followed`. None when the report stands.
/// The tree and `tsumugi session explain` both judge by this.
pub(crate) fn standing(
    reported: &State,
    seen: Option<State>,
    lost: Option<Duration>,
    followed: Followed,
) -> Option<(State, Overrule)> {
    if followed.asking {
        // Asked in its own dialog, which its program may not report.
        return reads_past(reported).then_some((State::Waiting(Wait::Input), Overrule::Transcript));
    }
    let after_lost = match &seen {
        Some(State::Working) if matches!(reported, State::Waiting(_)) => State::Working,
        Some(State::Background) => State::Background,
        _ => State::Done,
    };
    if let Some(state) = seen.and_then(|seen| past(reported, seen)) {
        return Some((state, Overrule::Screen));
    }
    if let Some(elapsed) = lost.filter(|_| matches!(reported, State::Working | State::Waiting(_))) {
        // What the report said ended without a report of its own; what the
        // screen now shows stands in its place, or the subagent that still
        // runs, which the screen need not show.
        return Some(match behind(&after_lost, followed.running) {
            Some(state) => (state, Overrule::Transcript),
            None => (after_lost, Overrule::Lost(elapsed)),
        });
    }
    behind(reported, followed.running).map(|state| (state, Overrule::Transcript))
}

/// What a session whose program reports `reported` stands as, now that its
/// screen reads as `seen`; none when the report stands, as
/// [`past_report`] tells.
fn past(reported: &State, seen: State) -> Option<State> {
    match (reported, &seen) {
        (reported, State::Waiting(_)) if reads_past(reported) => Some(seen),
        (reported, State::Working | State::Background) if ended(reported) => Some(seen),
        _ => None,
    }
}

/// What a session whose program reports `reported` stands as while a
/// subagent it started is `running` or not; none when the report stands.
pub(crate) fn behind(reported: &State, running: bool) -> Option<State> {
    (running && ended(reported)).then_some(State::Background)
}

/// Whether `reported` says the session's turn ended, which work it started
/// may still run behind.
pub(crate) fn ended(reported: &State) -> bool {
    matches!(reported, State::Done | State::Idle)
}

/// How a session stands whose program reports `reported`, when `adapter`
/// reads on its `screen` what the report does not tell: a request that waits
/// on the user while the report says it works or that its turn ended, as a
/// report the program never followed up would hide the request; a turn that
/// works under a report that the last one ended, as one that began with no
/// prompt of the user's, a notification say, is reported by no one; or work
/// still running behind a turn the report says ended, which brings the
/// session back once it ends. A dialog the user opened, such as a picker,
/// asks nothing of them and leaves the report standing.
#[cfg(test)]
fn past_report(
    reported: &State,
    adapter: &dyn tsumugi_agents::AgentAdapter,
    screen: &[String],
) -> Option<State> {
    past(reported, adapter.screen_state(screen)?)
}

/// Each agent and login `own` has sessions in, with the context the
/// first of those sessions `of` tells one for runs in, tried in turn; one whose sessions
/// tell none is left out.
async fn logins_of<F, Fut>(
    own: &[Session],
    of: F,
) -> Vec<(
    tsumugi_model::Agent,
    Option<PathBuf>,
    tsumugi_agents::AgentContext,
)>
where
    F: Fn(Session) -> Fut,
    Fut: std::future::Future<Output = Result<tsumugi_agents::AgentContext, String>>,
{
    let mut out: Vec<(
        tsumugi_model::Agent,
        Option<PathBuf>,
        tsumugi_agents::AgentContext,
    )> = Vec::new();
    for s in own {
        if out
            .iter()
            .any(|(agent, home, _)| *agent == s.agent && *home == s.home)
        {
            continue;
        }
        if let Ok(context) = of(s.clone()).await {
            out.push((s.agent, s.home.clone(), context));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Agent;
    use tsumugi_model::testing::{session, shell, tree};
    #[test]
    fn publications_expire_at_the_deadline_on_clock_reversal_or_a_change() {
        let generation = Arc::new(());
        let cache = Published {
            generation: generation.clone(),
            revision: 7,
            root: PathBuf::new(),
            at: 10,
            next: Some(20),
            calendar: false,
        };
        let fresh = |g: &Arc<()>, revision, now| cache.fresh(g, revision, &PathBuf::new(), now);
        assert!(fresh(&generation, 7, 19));
        assert!(!fresh(&generation, 7, 20));
        assert!(!fresh(&generation, 7, 9));
        assert!(!fresh(&Arc::new(()), 7, 11));
        assert!(!fresh(&generation, 8, 11));
    }

    #[test]
    fn codex_child_keeps_an_idle_turn_in_the_background_until_it_ends() {
        use std::io::Write;
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("sessions");
        std::fs::create_dir(&root).unwrap();
        let mut context = tsumugi_agents::AgentContext::builtin(Agent::Codex);
        context.home = Some(home.path().into());
        let mut parent = session("parent").state(State::Idle).build();
        parent.agent = Agent::Codex;
        parent.rest = Some(tsumugi_model::Rest::Exited);
        parent.session_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into();
        let child = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
        let rollout = |id: &str| root.join(format!("rollout-test-{id}.jsonl"));
        use serde_json::json;
        let spawn = json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"SubAgentActivity","kind":"started","agent_thread_id":child}}});
        std::fs::write(rollout(&parent.session_id), format!("{spawn}\n")).unwrap();
        let mut file = std::fs::File::create(rollout(child)).unwrap();
        writeln!(file,"{}",json!({"type":"session_meta","payload":{"id":child,"source":{"subagent":{"thread_spawn":{"parent_thread_id":parent.session_id}}}}})).unwrap();
        assert!(
            tsumugi_agents::adapter(parent.agent)
                .work_behind(&context, home.path(), &parent)
                .is_none()
        );
        parent.rest = None;
        let mut follower = tsumugi_agents::adapter(parent.agent)
            .work_behind(&context, home.path(), &parent)
            .unwrap();
        let mut state = || {
            standing(&parent.state, Some(State::Idle), None, follower.follow())
                .map_or(parent.state.clone(), |s| s.0)
        };
        assert_eq!(state(), State::Background);
        writeln!(
            file,
            "{}",
            json!({"type":"event_msg","payload":{"type":"task_complete"}})
        )
        .unwrap();
        assert_eq!(state(), State::Idle);
    }

    #[test]
    fn a_new_user_message_ends_the_previous_errors_relevance() {
        use tsumugi_model::conversation::{Message, Role};
        let mut messages = vec![Message {
            role: Role::Assistant,
            text: "HTTP 400\ndetails".into(),
            incoming: None,
            turn_error: true,
            thinking: false,
            narration: false,
            at_ms: None,
            tool: None,
        }];
        assert_eq!(turn_error(&messages).as_deref(), Some("HTTP 400…"));
        messages.push(Message {
            role: Role::User,
            incoming: None,
            turn_error: false,
            ..messages[0].clone()
        });
        assert_eq!(turn_error(&messages), None);
    }

    #[test]
    fn only_an_unexplained_failure_needs_a_turn_error() {
        let mut s = session("a").state(State::Failed).build();
        s.status_message = Some(" ".into());
        assert!(needs_error(&s));
        s.status_message = Some("limit".into());
        assert!(!needs_error(&s));
        s.status_message = None;
        s.state = State::Working;
        assert!(!needs_error(&s));
    }

    use super::*;

    #[test]
    fn the_workspace_of_what_starts_running_is_kept_once_and_only_then() {
        let sessions = [session("a").cwd("/api").build()];
        let terminals = [shell(7, "/notes")];
        let t = tree()
            .sessions(sessions.clone())
            .terminal(terminals[0].clone())
            .checkout("/api", "/api", "main")
            .found("/notes", None)
            .build();
        let mut ran = Ran::default();

        assert_eq!(
            ran.started(&t, &sessions, &terminals),
            [PathBuf::from("/api"), "/notes".into()]
        );
        assert!(ran.started(&t, &sessions, &terminals).is_empty());
        assert!(ran.started(&t, &[], &[]).is_empty());
        assert_eq!(
            ran.started(&t, &sessions, &[]),
            [PathBuf::from("/api")],
            "one that ended and runs again starts anew"
        );
    }

    #[tokio::test]
    async fn a_worktree_read_immediately_follows_branch_switches_and_detached_head() {
        use std::process::Command;

        const TRACE: &str = "TSUMUGI_TEST_WATCH_GIT";
        if std::env::var_os(TRACE).is_none() {
            let trace = tempfile::tempdir().unwrap();
            let path = trace.path().join("trace");
            let status = Command::new(std::env::current_exe().unwrap())
                .arg("a_worktree_read_immediately_follows")
                .env(TRACE, &path)
                .env("GIT_TRACE2_EVENT", &path)
                .status()
                .unwrap();
            assert!(status.success());
            assert!(path.exists());
            return;
        }
        let starts = || {
            std::fs::read_to_string(std::env::var_os(TRACE).unwrap())
                .unwrap()
                .lines()
                .filter(|line| line.contains(r#""event":"start""#))
                .count()
        };

        fn git(dir: &std::path::Path, args: &[&str]) {
            let result = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }

        let repo = tempfile::tempdir().unwrap();
        git(repo.path(), &["init", "--quiet", "--initial-branch=first"]);
        git(repo.path(), &["config", "user.name", "Tsumugi test"]);
        git(
            repo.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        std::fs::write(repo.path().join("file"), "one").unwrap();
        git(repo.path(), &["add", "file"]);
        git(repo.path(), &["commit", "--quiet", "-m", "initial"]);
        git(repo.path(), &["branch", "base"]);
        git(repo.path(), &["config", "branch.first.tsumugiBase", "base"]);

        // An index written just now is copied anew each time.
        std::fs::File::options()
            .write(true)
            .open(repo.path().join(".git/index"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(60))
            .unwrap();

        let sessions = [session("s").cwd(repo.path()).build()];
        let mut cache = HashMap::new();
        let first = inspect(&sessions, &[], &[], &mut cache).await;
        assert_eq!(
            first[repo.path()]
                .as_ref()
                .and_then(|worktree| worktree.branch.as_deref()),
            Some("first")
        );

        let mut standings = HashMap::new();
        let now = Instant::now();
        let read = super::super::standings::read;
        read(&mut standings, repo.path(), false, now).await;
        let initial = starts();
        assert!(initial > 0);
        let trace = std::fs::read_to_string(std::env::var_os(TRACE).unwrap()).unwrap();
        assert!(!trace.contains("--name-status"));
        assert_eq!(
            trace
                .lines()
                .filter(|line| line.contains(r#""event":"start""#) && line.contains("--numstat"))
                .count(),
            1
        );
        inspect(&sessions, &[], &[], &mut cache).await;
        read(
            &mut standings,
            repo.path(),
            false,
            now + Duration::from_secs(15),
        )
        .await;
        assert_eq!(starts(), initial);
        std::fs::write(repo.path().join("file"), "two").unwrap();
        let edited = read(
            &mut standings,
            repo.path(),
            true,
            now + Duration::from_secs(16),
        )
        .await
        .unwrap();
        assert_eq!(edited.added, 1);
        assert_eq!(starts(), initial + 1);
        read(
            &mut standings,
            repo.path(),
            false,
            now + Duration::from_secs(30),
        )
        .await;
        assert!(starts() > initial + 1);
        let expired = starts();
        cache.clear();
        inspect(&sessions, &[], &[], &mut cache).await;
        assert!(starts() > expired);

        git(repo.path(), &["switch", "--quiet", "-c", "next"]);
        let next = inspect(&sessions, &[], &[], &mut cache).await;
        assert_eq!(
            next[repo.path()]
                .as_ref()
                .and_then(|worktree| worktree.branch.as_deref()),
            Some("next")
        );

        git(repo.path(), &["switch", "--quiet", "--detach"]);
        let detached = inspect(&sessions, &[], &[], &mut cache).await;
        assert_eq!(
            detached[repo.path()]
                .as_ref()
                .and_then(|worktree| worktree.branch.as_deref()),
            None
        );
    }

    fn screen(name: &str) -> Vec<String> {
        let path = format!(
            "{}/../agents/tests/screens/{name}.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .lines()
            .map(String::from)
            .collect()
    }

    #[test]
    fn a_request_on_screen_wins_over_a_report_of_working() {
        let on = |agent: Agent, name: &str| {
            past_report(
                &State::Working,
                tsumugi_agents::adapter(agent),
                &screen(name),
            )
        };
        assert!(
            matches!(
                on(Agent::OpenCode, "opencode-permission"),
                Some(State::Waiting(_))
            ),
            "{:?}",
            on(Agent::OpenCode, "opencode-permission")
        );
        assert_eq!(on(Agent::OpenCode, "opencode-working"), None);
        assert_eq!(on(Agent::Claude, "working"), None);
    }

    #[test]
    fn a_picker_the_user_opened_while_the_agent_works_leaves_it_working() {
        let claude = tsumugi_agents::adapter(Agent::Claude);
        assert_eq!(
            past_report(&State::Working, claude, &screen("model-while-working")),
            None
        );
    }

    #[test]
    fn a_request_on_screen_wins_over_a_report_that_the_turn_ended() {
        let opencode = tsumugi_agents::adapter(Agent::OpenCode);
        for reported in [State::Idle, State::Done] {
            assert!(
                matches!(
                    past_report(&reported, opencode, &screen("opencode-permission")),
                    Some(State::Waiting(_))
                ),
                "{reported:?}"
            );
        }
        assert_eq!(
            past_report(&State::Failed, opencode, &screen("opencode-permission")),
            None,
            "a failure stands"
        );
    }

    #[test]
    fn a_turn_working_on_screen_wins_over_a_report_that_the_previous_one_ended() {
        let claude = tsumugi_agents::adapter(Agent::Claude);
        for reported in [State::Idle, State::Done] {
            assert_eq!(
                past_report(&reported, claude, &screen("working")),
                Some(State::Working),
                "{reported:?}"
            );
            assert_eq!(
                past_report(&reported, claude, &screen("model-while-working")),
                None,
                "a picker opened while it works is no turn: {reported:?}"
            );
            assert_eq!(
                past_report(&reported, claude, &screen("after-a-reply")),
                None
            );
        }
        for reported in [State::Failed, State::Waiting(tsumugi_model::Wait::Input)] {
            assert_eq!(
                past_report(&reported, claude, &screen("working")),
                None,
                "{reported:?}"
            );
        }
    }

    #[test]
    fn a_finished_turn_with_work_running_behind_it_stands_in_the_background() {
        let claude = tsumugi_agents::adapter(Agent::Claude);
        for reported in [State::Done, State::Idle] {
            assert_eq!(
                past_report(&reported, claude, &screen("background-work")),
                Some(State::Background),
                "{reported:?}"
            );
            assert_eq!(
                past_report(&reported, claude, &screen("after-a-reply")),
                None
            );
        }
    }

    #[test]
    fn work_running_behind_neither_a_working_turn_nor_a_failure_changes_it() {
        let claude = tsumugi_agents::adapter(Agent::Claude);
        for reported in [State::Working, State::Failed] {
            assert_eq!(
                past_report(&reported, claude, &screen("background-work")),
                None
            );
        }
    }

    #[test]
    fn a_subagent_running_behind_a_finished_turn_stands_it_in_the_background() {
        assert_eq!(behind(&State::Done, true), Some(State::Background));
        assert_eq!(behind(&State::Idle, true), Some(State::Background));
        assert_eq!(behind(&State::Done, false), None);
        assert_eq!(behind(&State::Working, true), None);
        assert_eq!(behind(&State::Failed, true), None);
        assert_eq!(
            behind(&State::Waiting(tsumugi_model::Wait::Input), true),
            None
        );
    }

    #[test]
    fn a_question_unanswered_in_the_transcript_stands_the_session_waiting_on_you() {
        use tsumugi_model::Wait;
        let asking = Followed {
            asking: true,
            running: false,
        };
        for reported in [State::Working, State::Done, State::Idle] {
            assert_eq!(
                standing(&reported, None, None, asking),
                Some((State::Waiting(Wait::Input), Overrule::Transcript)),
                "{reported:?}"
            );
        }
        assert_eq!(
            standing(
                &State::Done,
                Some(State::Background),
                None,
                Followed {
                    asking: true,
                    running: true
                }
            ),
            Some((State::Waiting(Wait::Input), Overrule::Transcript)),
            "a question outweighs work running behind it"
        );
        for reported in [State::Failed, State::Waiting(Wait::Permission)] {
            assert_eq!(
                standing(&reported, None, None, asking),
                None,
                "{reported:?}"
            );
        }
    }

    #[test]
    fn a_turn_a_hook_ended_is_read_past_as_a_turn_a_report_ended() {
        // The hook turns a report of working into done, before this.
        let done = State::Done;
        let at = |seen, running| {
            standing(
                &done,
                seen,
                None,
                Followed {
                    running,
                    asking: false,
                },
            )
        };

        assert_eq!(at(None, false), None);
        assert_eq!(
            at(Some(State::Working), false),
            Some((State::Working, Overrule::Screen))
        );
        assert_eq!(
            at(None, true),
            Some((State::Background, Overrule::Transcript))
        );
    }

    #[test]
    fn a_report_set_aside_is_set_aside_for_one_reason() {
        use tsumugi_model::Wait;
        let (idle, lost) = (Some(State::Idle), Some(Duration::from_secs(23)));
        let at = |reported: State, seen: Option<State>, lost, running| {
            standing(
                &reported,
                seen,
                lost,
                Followed {
                    running,
                    asking: false,
                },
            )
        };

        assert_eq!(
            at(State::Working, idle.clone(), lost, false),
            Some((State::Done, Overrule::Lost(Duration::from_secs(23))))
        );
        assert_eq!(at(State::Working, idle.clone(), None, false), None);
        assert_eq!(at(State::Working, idle.clone(), None, true), None);
        for reported in [State::Working, State::Waiting(Wait::Input)] {
            assert_eq!(
                at(reported, idle.clone(), lost, true),
                Some((State::Background, Overrule::Transcript)),
                "Antigravity reports no end of a turn its subagents outlive"
            );
        }
        assert_eq!(
            at(
                State::Waiting(Wait::Input),
                Some(State::Working),
                lost,
                true
            ),
            Some((State::Working, Overrule::Lost(Duration::from_secs(23))))
        );
        assert_eq!(
            at(State::Working, Some(State::Background), lost, false),
            Some((State::Background, Overrule::Lost(Duration::from_secs(23)))),
            "no spinner, work running behind: the turn ended"
        );
        assert_eq!(
            at(
                State::Working,
                Some(State::Waiting(Wait::Input)),
                None,
                false
            ),
            Some((State::Waiting(Wait::Input), Overrule::Screen))
        );
        assert_eq!(
            at(
                State::Done,
                Some(State::Waiting(Wait::Permission)),
                None,
                false
            ),
            Some((State::Waiting(Wait::Permission), Overrule::Screen))
        );
        assert_eq!(
            at(State::Done, Some(State::Working), None, false),
            Some((State::Working, Overrule::Screen))
        );
        assert_eq!(
            at(State::Done, Some(State::Background), None, true),
            Some((State::Background, Overrule::Screen))
        );
        assert_eq!(
            at(State::Done, idle.clone(), None, true),
            Some((State::Background, Overrule::Transcript))
        );
        assert_eq!(at(State::Done, idle, None, false), None);
        assert_eq!(at(State::Working, None, None, true), None);
    }

    #[test]
    fn the_screen_is_read_past_a_report_of_working_done_or_idle_alone() {
        assert!(reads_past(&State::Working));
        assert!(reads_past(&State::Done));
        assert!(reads_past(&State::Idle));
        assert!(!reads_past(&State::Failed));
        assert!(!reads_past(&State::Waiting(tsumugi_model::Wait::Input)));
    }

    #[test]
    fn the_screen_is_read_under_a_report_of_waiting_without_reading_past_it_at_once() {
        use tsumugi_model::Wait;
        for state in [
            State::Working,
            State::Done,
            State::Idle,
            State::Waiting(Wait::Permission),
            State::Waiting(Wait::Input),
            State::Waiting(Wait::Other("a login".into())),
        ] {
            assert!(reads_screen(&state), "{state:?}");
        }
        assert!(!reads_screen(&State::Failed));

        // A report of Waiting(Permission) is not immediately replaced by what the screen reads.
        for seen in [
            State::Waiting(Wait::Input),
            State::Idle,
            State::Working,
            State::Background,
        ] {
            assert_eq!(
                standing(
                    &State::Waiting(Wait::Permission),
                    Some(seen),
                    None,
                    Followed::default()
                ),
                None
            );
        }
    }

    #[test]
    fn a_lost_report_of_waiting_recovers_to_done_background_or_working_unless_a_question_waits() {
        use tsumugi_model::Wait;
        let lost = Some(Duration::from_secs(20));
        for wait in [Wait::Permission, Wait::Input, Wait::Other("a login".into())] {
            let reported = State::Waiting(wait);
            for (seen, expected) in [
                (State::Idle, State::Done),
                (State::Background, State::Background),
                (State::Working, State::Working),
            ] {
                assert_eq!(
                    standing(&reported, Some(seen.clone()), lost, Followed::default()),
                    Some((expected, Overrule::Lost(Duration::from_secs(20)))),
                    "{reported:?} / {seen:?}"
                );
                assert_eq!(
                    standing(
                        &reported,
                        Some(seen),
                        lost,
                        Followed {
                            asking: true,
                            running: false,
                        }
                    ),
                    None,
                    "a question unanswered in the transcript holds {reported:?}"
                );
            }
        }
    }

    #[test]
    fn host_held_approvals_and_waits_stand_even_after_a_waiting_report_is_lost() {
        use tsumugi_model::Wait;
        use tsumugi_protocol::{ChoiceOption, ChoiceQuestion};

        let lost = Some(Duration::from_secs(20));
        let question = ChoiceQuestion {
            header: "Secret".into(),
            text: "Allow?".into(),
            options: vec![ChoiceOption {
                label: "Allow".into(),
                about: String::new(),
            }],
            multiple: false,
            allows_own: false,
        };
        let (approval, _rx) = crate::approvals::hold("s-held-approval", question, || {});
        for seen in [State::Idle, State::Working, State::Background] {
            let mut c = session("s").state(State::Waiting(Wait::Permission)).build();
            c.id = "s-held-approval".into();
            c.status_message = Some("Bash(rm)".into());
            let overruled =
                standing(&c.state, Some(seen), lost, Followed::default()).map(|(state, _)| state);
            apply_standing(&mut c, false, overruled);
            assert_eq!(c.state, State::Waiting(Wait::Input));
            assert_eq!(c.status_message, None);
        }
        drop(approval);

        let mut c = session("s").state(State::Waiting(Wait::Permission)).build();
        c.id = "s-held-approval".into();
        let overruled =
            standing(&c.state, Some(State::Idle), lost, Followed::default()).map(|(s, _)| s);
        apply_standing(&mut c, false, overruled);
        assert_eq!(c.state, State::Done);

        // A `wait` tool call held open turns a recovered Working or Background into Awaiting.
        let held_wait = crate::delegation::awaiting::hold(Some(991));
        for seen in [State::Working, State::Background] {
            let mut c = session("s").state(State::Waiting(Wait::Input)).build();
            let overruled =
                standing(&c.state, Some(seen), lost, Followed::default()).map(|(s, _)| s);
            apply_standing(&mut c, crate::delegation::awaiting::waits(991), overruled);
            assert_eq!(c.state, State::Awaiting);
        }
        drop(held_wait);

        // A hook that told of a permission dialog drops out once the dialog is gone and never puts Waiting back.
        let (mut tells, start) = (crate::hooked::Tells::default(), Instant::now());
        tells.tell("s-hook", crate::hooked::Told::Permission, start);
        assert_eq!(
            tells
                .adjust(
                    "s-hook",
                    &State::Working,
                    Some(&State::Idle),
                    start + Duration::from_secs(1)
                )
                .map(|h| h.state),
            Some(State::Waiting(Wait::Permission))
        );
        assert_eq!(
            tells.adjust(
                "s-hook",
                &State::Working,
                Some(&State::Idle),
                start + Duration::from_secs(4)
            ),
            None
        );
        assert_eq!(
            tells.adjust(
                "s-hook",
                &State::Working,
                Some(&State::Idle),
                start + Duration::from_secs(25)
            ),
            None
        );
    }

    #[test]
    fn no_real_dialog_of_any_agent_reads_as_idle_working_or_in_the_background() {
        let lines = |text: &str| -> Vec<String> { text.lines().map(String::from).collect() };
        let recorded_dialogs = [
            (Agent::Claude, "model"),
            (Agent::Claude, "model-while-working"),
            (Agent::Claude, "model-while-working-named"),
            (Agent::Claude, "config"),
            (Agent::Claude, "permissions"),
            (Agent::Claude, "mcp"),
            (Agent::Claude, "theme"),
            (Agent::Claude, "dev-channels"),
            (Agent::Pi, "pi-trust"),
            (Agent::Pi, "pi-model"),
            (Agent::OpenCode, "opencode-permission"),
        ];
        for (agent, name) in recorded_dialogs {
            let adapter = tsumugi_agents::adapter(agent);
            let rows = screen(name);
            let seen = adapter.screen_state(&rows);
            assert!(
                !matches!(seen, Some(State::Idle | State::Working | State::Background)),
                "{agent:?} {name}: {seen:?}"
            );
        }

        let inline_dialogs = [
            (
                Agent::Claude,
                "╭──────────────────────────────────────────╮\n│ Do you trust the files in this folder?   │\n│ ❯ 1. Yes, proceed                        │\n│   2. No, exit                            │\n╰──────────────────────────────────────────╯",
            ),
            (
                Agent::Codex,
                "Select Model and Effort\n\n› 1. gpt-5.1-codex (current)\n  2. gpt-5.1-codex-mini\n\n↑/↓ to move, enter to select, esc to dismiss",
            ),
            (
                Agent::Codex,
                "Do you want to run this command?\n\n› 1. Yes, proceed (y)\n  2. No (esc)\n\nPress enter to confirm or esc to cancel",
            ),
            (
                Agent::Codex,
                "Question 1/1 (1 unanswered)\nChoose an option.\n\n  › 1. Option 1\n    2. Option 2\n\n  tab to add notes | enter to submit answer | esc to interrupt",
            ),
            (
                Agent::Cursor,
                "Run this command?\n→ Run (once) (y)\nSkip (esc or n)",
            ),
            (
                Agent::Cursor,
                "Workspace Trust Required\n[a] Trust this workspace",
            ),
            (
                Agent::Antigravity,
                "Run command?\nAllow once  Always allow  Deny",
            ),
            (
                Agent::Antigravity,
                "Select a model\nEnter to select · Esc to cancel",
            ),
            (
                Agent::Antigravity,
                "Question 1/1: Pick a colour\n\n> 1. Red\n  2. Green\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel                                        auto · Gemini 4 Hydrogen · low",
            ),
            (
                Agent::Antigravity,
                "> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm",
            ),
        ];
        for (agent, shown) in inline_dialogs {
            let adapter = tsumugi_agents::adapter(agent);
            let rows = lines(shown);
            let seen = adapter.screen_state(&rows);
            assert!(
                !matches!(seen, Some(State::Idle | State::Working | State::Background)),
                "{agent:?}: {seen:?}\n{shown}"
            );
        }
    }

    #[tokio::test]
    async fn a_login_is_asked_through_the_first_of_its_sessions_whose_context_is_known() {
        let own = [
            session("lost").profile("claude-work", Some("/w")).build(),
            session("kept").profile("claude-work", Some("/w")).build(),
            session("other").profile("claude-work", Some("/w")).build(),
            session("mine").build(),
        ];
        let of = |s: Session| async move {
            match s.name != "lost" {
                true => Ok(tsumugi_agents::AgentContext {
                    shell: s.name,
                    ..tsumugi_agents::AgentContext::builtin(Agent::Claude)
                }),
                false => Err("no record".to_string()),
            }
        };

        let asked: Vec<(Option<PathBuf>, String)> = logins_of(&own, of)
            .await
            .into_iter()
            .map(|(_, home, context)| (home, context.shell))
            .collect();

        assert_eq!(
            asked,
            [(Some("/w".into()), "kept".into()), (None, "mine".into())]
        );
    }
}

#[test]
fn continuous_work_keeps_its_start_across_listings_and_resets_after_a_break() {
    let mut starts = HashMap::new();
    let mut rows = [Session {
        state: State::Working,
        ..Default::default()
    }];
    track_work(&mut starts, &mut rows, 100);
    rows[0].state = State::Background;
    track_work(&mut starts, &mut rows, 200);
    assert_eq!(rows[0].working_since_ms, Some(100));
    rows[0].state = State::Idle;
    track_work(&mut starts, &mut rows, 300);
    assert_eq!(rows[0].working_since_ms, None);
    rows[0].state = State::Working;
    track_work(&mut starts, &mut rows, 400);
    assert_eq!(rows[0].working_since_ms, Some(400));
    track_work(&mut starts, &mut [], 500);
    assert!(starts.is_empty());
}
