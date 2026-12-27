//! Catch Up reads the work the host already holds.

use std::collections::BTreeSet;
use std::path::PathBuf;

use tsumugi_model::{Session, State, Tree};
use tsumugi_protocol::{Answer, TreeWork};

use crate::delegation::app::{root, with_store};
use crate::watch::Watched;

/// What the work host's tree adds to what the store holds of Catch Up.
pub(crate) fn tree_work(watched: &Watched) -> TreeWork {
    let host = watched.host();
    let tree = host.work().tree();
    TreeWork {
        listed: tree.listed.clone(),
        projects: tree.projects.clone(),
        replies: tree.replies.clone(),
        failing: tree.failing.clone(),
        held_starts: tree.held_starts.clone(),
        ..TreeWork::default()
    }
}

pub(crate) async fn read(watched: &Watched) -> Result<Answer, String> {
    let work = tree_work(watched);
    let records = with_store(&root(), |store| store.session_records())
        .await
        .map_err(|e| e.message)?;
    let mut replies = Vec::new();
    for bot in work
        .projects
        .iter()
        .filter(|p| !p.archived)
        .flat_map(|p| &p.bots)
    {
        let live = work
            .sessions()
            .iter()
            .find(|s| s.home_chat.as_ref() == Some(&bot.id));
        if let Some(reply) = crate::bots::chat::previous(bot, &records, live, None).await {
            replies.push((bot.project.clone(), reply));
        }
    }
    with_store(&root(), move |store| {
        store.read_with_replies(&work, replies)
    })
    .await
    .map(Answer::CatchUp)
    .map_err(|error| error.message)
}

pub(crate) async fn acknowledge(through: u64) -> Result<Answer, String> {
    with_store(&root(), move |store| store.ack_catch_up(through))
        .await
        .map(Answer::CatchUpAcknowledged)
        .map_err(|error| error.message)
}

#[derive(Clone)]
pub(crate) struct SessionFailure {
    pub(crate) session: Session,
    pub(crate) workspace: PathBuf,
    pub(crate) at_ms: u64,
}

#[derive(Default)]
pub(crate) struct Failures {
    failed: Option<BTreeSet<String>>,
    pending: Vec<SessionFailure>,
}

impl Failures {
    pub(crate) fn look(&mut self, tree: &Tree, at_ms: u64) {
        let mut failed = BTreeSet::new();
        for workspace in &tree.workspaces {
            for session in workspace.sessions().filter(|session| {
                session.rest.is_none() && session.state == State::Failed && !session.is_worker()
            }) {
                failed.insert(session.id.clone());
                // The first list is a baseline. A failed state that was already
                // present when the host started cannot date a new failure.
                if self
                    .failed
                    .as_ref()
                    .is_some_and(|before| !before.contains(&session.id))
                {
                    self.pending.push(SessionFailure {
                        session: session.clone(),
                        workspace: workspace.root.clone(),
                        at_ms,
                    });
                }
            }
        }
        self.failed = Some(failed);
    }

    pub(crate) async fn save(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let batch = self.pending.clone();
        match with_store(&root(), move |store| store.record_catch_up_failures(&batch)).await {
            Ok(()) => self.pending.clear(),
            Err(error) => tracing::warn!(%error, "Cannot record Catch Up session failures"),
        }
    }

    #[cfg(test)]
    pub(crate) fn pending(&self) -> &[SessionFailure] {
        &self.pending
    }
}
