//! The live processes of each session shown, for its overview.

use std::time::Duration;

use tsumugi_protocol::DetailsChange;

use super::{Watched, shown_sessions};
use crate::processes::Sampler;

pub(super) async fn watch(mut watched: Watched) {
    let mut sampler = None;
    loop {
        let sessions: Vec<_> = shown_sessions(&watched.seen(), |s| s.details && s.overview)
            .into_iter()
            .map(|(session, _)| session)
            .collect();
        if sessions.is_empty() {
            sampler = None;
        } else {
            let mut current: Sampler = sampler.take().unwrap_or_default();
            if let Ok((next, sessions, samples)) = crate::environment::spawn_blocking(move || {
                let samples = current.sample_all(&sessions);
                (current, sessions, samples)
            })
            .await
            {
                sampler = Some(next);
                watched.record(
                    sessions
                        .into_iter()
                        .zip(samples)
                        .map(|(session, processes)| DetailsChange::Processes {
                            session: session.id,
                            processes,
                        }),
                );
            }
        }
        watched
            .wait(Duration::from_secs(2), |seen| {
                seen.iter()
                    .map(|s| {
                        (
                            s.session.as_ref().map(|s| s.id.clone()),
                            s.sight.overview,
                            s.sight.details,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .await;
    }
}
