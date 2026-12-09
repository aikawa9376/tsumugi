//! Capture at a stop hook, or as the session listing sees a turn finish.
//! The store keeps where to retire the refs, and Git keeps the file states.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tsumugi_model::{Session, SessionId, State};
use tsumugi_protocol::{Answer, TurnSnapshot, TurnSnapshotKind, TurnSnapshotsRead};
use tsumugi_vcs::turn_snapshots::{Kind, TurnSnapshots, location};

use crate::delegation::app::{root, with_store};
use crate::watch::Watched;

type Result<T> = std::result::Result<T, String>;

/// A rewind changes the worktree shared by every session in it.
type WorktreeLocks = HashMap<PathBuf, Weak<AsyncMutex<()>>>;

static WORKTREES: LazyLock<Mutex<WorktreeLocks>> = LazyLock::new(Default::default);
static STOPS: LazyLock<Mutex<HashMap<SessionId, u64>>> = LazyLock::new(Default::default);

async fn lock(git_dir: &Path) -> OwnedMutexGuard<()> {
    let lock = {
        let mut worktrees = WORKTREES.lock().expect("the snapshot worktree table");
        worktrees.retain(|_, lock| lock.strong_count() != 0);
        worktrees
            .get(git_dir)
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                let lock = Arc::new(AsyncMutex::new(()));
                worktrees.insert(git_dir.to_path_buf(), Arc::downgrade(&lock));
                lock
            })
    };
    lock.lock_owned().await
}

pub(crate) async fn prepare(root: &Path, id: SessionId, cwd: &Path) -> Result<()> {
    keep(root, id, cwd, true).await
}

pub(crate) async fn stopped(root: &Path, id: SessionId, cwd: &Path) {
    match keep(root, id, cwd, false).await {
        Ok(()) => {
            let mut stops = STOPS.lock().expect("the stop count table");
            *stops.entry(id).or_default() += 1;
        }
        Err(error) => tracing::warn!(%error, %id, "cannot save the turn snapshot"),
    }
}

async fn keep(root: &Path, id: SessionId, cwd: &Path, starting: bool) -> Result<()> {
    let Some((worktree, git_dir)) = location(cwd).await else {
        return Ok(());
    };
    let _locked = lock(&git_dir).await;
    let dir = worktree.clone();
    let active = with_store(root, move |store| store.keep_turn_scope(id, &git_dir, &dir))
        .await
        .map_err(|error| error.to_string())?;
    if active {
        let snapshots = TurnSnapshots::new(&worktree, id);
        if starting {
            snapshots.prepare().await?;
        } else {
            snapshots.capture().await?;
        }
    }
    Ok(())
}

/// The turn ends of agents that report their standing without a stop hook,
/// or whose hook never ran, can be seen in consecutive successful listings.
#[derive(Default)]
pub(crate) struct Observed(HashMap<SessionId, (bool, u64)>);

impl Observed {
    pub(crate) async fn look(&mut self, sessions: &[Session]) {
        let root = root();
        let mut now = HashMap::new();
        for session in sessions.iter().filter(|s| s.rest.is_none()) {
            let Some(id) = session.delegation else {
                continue;
            };
            let count = STOPS
                .lock()
                .expect("the stop count table")
                .get(&id)
                .copied()
                .unwrap_or_default();
            if can_rewind(session)
                && self.0.get(&id) == Some(&(true, count))
                && let Err(error) = keep(&root, id, &session.cwd, false).await
            {
                tracing::warn!(%error, %id, "cannot save a turn seen to end");
            }
            let in_turn = matches!(
                session.state,
                State::Working | State::Background | State::Waiting(_) | State::Awaiting
            );
            now.insert(id, (in_turn, count));
        }
        STOPS
            .lock()
            .expect("the stop count table")
            .retain(|id, _| now.contains_key(id));
        self.0 = now;
    }
}

pub(crate) async fn read(session: &Session) -> Result<Option<TurnSnapshotsRead>> {
    let Some(id) = session.delegation.filter(|_| session.rest.is_none()) else {
        return Ok(None);
    };
    let Some((worktree, git_dir)) = location(&session.cwd).await else {
        return Ok(None);
    };
    let _locked = lock(&git_dir).await;
    let active = with_store(&root(), move |store| store.turn_scope_active(id, &git_dir))
        .await
        .map_err(|error| error.to_string())?;
    if active == Some(false) {
        return Ok(None);
    }
    let snapshots = TurnSnapshots::new(&worktree, id).list().await?;
    Ok(Some(TurnSnapshotsRead {
        worktree,
        snapshots: snapshots
            .into_iter()
            .map(|point| TurnSnapshot {
                number: point.number,
                kind: match point.kind {
                    Kind::Start => TurnSnapshotKind::Start,
                    Kind::Turn => TurnSnapshotKind::Turn,
                    Kind::BeforeRewind => TurnSnapshotKind::BeforeRewind,
                },
                commit: point.commit,
                at_ms: point.at_ms,
            })
            .collect(),
    }))
}

pub(crate) async fn rewind(
    watched: &Watched,
    session: &str,
    worktree: &Path,
    number: u64,
) -> Result<Answer> {
    let (dir, git_dir) = location(worktree)
        .await
        .filter(|(dir, _)| dir == worktree)
        .ok_or_else(|| "The worktree is no longer available".to_owned())?;
    let _locked = lock(&git_dir).await;
    let id = ready(session, &dir).await?;
    active(id, git_dir.clone()).await?;
    let check_again = async {
        if ready(session, &dir).await? != id {
            return Err("The session changed before the rewind".into());
        }
        active(id, git_dir).await
    };
    TurnSnapshots::new(&dir, id)
        .rewind(number, check_again)
        .await?;
    watched.read_again();
    Ok(Answer::Done)
}

async fn active(id: SessionId, git_dir: PathBuf) -> Result<()> {
    if with_store(&root(), move |store| store.turn_scope_active(id, &git_dir))
        .await
        .map_err(|error| error.to_string())?
        != Some(true)
    {
        return Err("The turn snapshots are no longer available".into());
    }
    Ok(())
}

async fn ready(selected: &str, worktree: &Path) -> Result<SessionId> {
    let (sessions, _) =
        crate::watch::read_sessions(&crate::daemon::daemon(), &Default::default()).await?;
    ready_in(&sessions, selected, worktree).await
}

async fn ready_in(sessions: &[Session], selected: &str, worktree: &Path) -> Result<SessionId> {
    let mut found = None;
    for session in sessions.iter().filter(|s| s.rest.is_none()) {
        if session.id != selected && can_rewind(session) {
            continue;
        }
        if !location(&session.cwd)
            .await
            .is_some_and(|(dir, _)| dir == worktree)
        {
            continue;
        }
        if !can_rewind(session) {
            return Err(format!(
                "Wait for {} to finish its turn before rewinding",
                session.name
            ));
        }
        if session.id == selected {
            found = session.delegation;
        }
    }
    found.ok_or_else(|| "The session is no longer in this worktree".into())
}

pub(crate) fn can_rewind(session: &Session) -> bool {
    matches!(session.state, State::Idle | State::Done | State::Failed)
}

/// Deleting a linked worktree removes its refs with the admin directory.
/// A retired session or task with a surviving checkout needs explicit cleanup.
pub(crate) async fn sweep(root: &Path) -> Result<()> {
    let retired = with_store(root, |store| store.retired_turn_scopes())
        .await
        .map_err(|error| error.to_string())?;
    for (id, git_dir) in retired {
        let _locked = lock(&git_dir).await;
        if git_dir.is_dir()
            && let Err(error) = TurnSnapshots::retire_at(&git_dir, id).await
        {
            tracing::warn!(%error, %id, path = %git_dir.display(), "cannot retire turn snapshot refs");
            continue;
        }
        with_store(root, move |store| store.retired_turn_scope(id, &git_dir))
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
