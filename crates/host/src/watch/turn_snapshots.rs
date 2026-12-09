use std::time::Duration;

use tsumugi_protocol::DetailsChange;

use super::{Watched, shown_sessions};

pub(super) async fn watch(mut watched: Watched) {
    loop {
        for (session, _) in shown_sessions(&watched.seen(), |s| s.turn_snapshots) {
            match crate::turn_snapshots::read(&session).await {
                Ok(read) => watched.record([DetailsChange::TurnSnapshots {
                    session: session.id,
                    read,
                }]),
                Err(error) => tracing::warn!(%error, "cannot read turn snapshots"),
            }
        }
        watched
            .wait(Duration::from_secs(2), |seen| {
                seen.iter()
                    .filter(|s| s.sight.turn_snapshots)
                    .filter_map(|s| s.session.as_ref().map(|s| (s.id.clone(), s.cwd.clone())))
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

pub(super) async fn retire() {
    let root = crate::delegation::app::root();
    loop {
        if let Err(error) = crate::turn_snapshots::sweep(&root).await {
            tracing::warn!(%error, "cannot retire expired turn snapshots");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}
