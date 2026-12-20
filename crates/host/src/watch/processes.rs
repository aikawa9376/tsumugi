//! The processes and listening ports of the sessions shown in the overview.

use std::time::Duration;

use tokio::time::Instant;
use tsumugi_protocol::DetailsChange;

use super::{Watched, shown_sessions};
use crate::processes::{Process, Sampler};
use crate::work::Seen;

const PROCESSES_EVERY: Duration = Duration::from_secs(2);
const PORTS_EVERY: Duration = Duration::from_secs(5);

struct Deadlines {
    processes: Instant,
    ports: Instant,
}

impl Deadlines {
    fn new(now: Instant) -> Self {
        Self {
            processes: now,
            ports: now,
        }
    }

    fn due(&self, now: Instant, refresh: bool) -> (bool, bool) {
        (
            refresh || now >= self.processes,
            refresh || now >= self.ports,
        )
    }

    fn read(&mut self, now: Instant, (processes, ports): (bool, bool)) {
        if processes {
            self.processes = now + PROCESSES_EVERY;
        }
        if ports {
            self.ports = now + PORTS_EVERY;
        }
    }

    fn next(&self) -> Instant {
        self.processes.min(self.ports)
    }
}

#[derive(Default)]
struct Sample {
    sampler: Sampler,
    rows: Vec<Vec<Process>>,
}

fn overview_sessions(seen: &[Seen]) -> Vec<(String, Option<u32>)> {
    if let Some(w) = seen.iter().find(|w| w.sight.details && w.sight.all_ports) {
        return w
            .port_sessions
            .iter()
            .map(|s| (s.id.clone(), s.pid))
            .collect();
    }
    seen.iter()
        .filter(|window| window.sight.details && (window.sight.overview || window.sight.ports))
        .filter_map(|window| window.session.as_ref())
        .map(|session| (session.id.clone(), session.pid))
        .collect()
}

pub(super) async fn watch(mut watched: Watched) {
    let mut sample = None;
    let mut deadlines = Deadlines::new(Instant::now());
    let mut shown = Vec::new();
    let mut request = watched.read_request();
    loop {
        let seen = watched.seen();
        let current = overview_sessions(&seen);
        let read_request = watched.read_request();
        let refresh = shown != current || request != read_request || sample.is_none();
        shown = current;
        request = read_request;

        if shown.is_empty() {
            sample = None;
            tokio::select! {
                _ = Watched::sight_changes(&mut watched.seen, Some(Vec::new()), &overview_sessions) => {}
                _ = Watched::raised(&mut watched.again) => {}
            }
            continue;
        }

        let (read_processes, read_ports) = deadlines.due(Instant::now(), refresh);
        if read_processes || read_ports {
            let sessions: Vec<_> =
                if let Some(w) = seen.iter().find(|w| w.sight.details && w.sight.all_ports) {
                    w.port_sessions.clone()
                } else {
                    shown_sessions(&seen, |s| s.details && (s.overview || s.ports))
                        .into_iter()
                        .map(|(session, _)| session)
                        .collect()
                };
            let process_ids: Vec<_> = seen
                .iter()
                .filter(|w| w.sight.details && w.sight.overview)
                .filter_map(|w| w.sight.session.clone())
                .collect();
            let mut next: Sample = sample.take().unwrap_or_default();
            if let Ok((next, changes)) = crate::environment::spawn_blocking(move || {
                if read_processes {
                    next.rows = next.sampler.sample_all(&sessions);
                }
                let mut changes = Vec::new();
                if read_processes {
                    changes.extend(
                        sessions
                            .iter()
                            .zip(&next.rows)
                            .filter(|(s, _)| process_ids.contains(&s.id))
                            .map(|(session, rows)| DetailsChange::Processes {
                                session: session.id.clone(),
                                processes: rows.clone(),
                            }),
                    );
                }
                if read_ports {
                    let groups = crate::ports::for_sessions(&next.rows);
                    changes.extend(sessions.into_iter().zip(groups).map(|(session, ports)| {
                        DetailsChange::Ports {
                            session: session.id,
                            ports,
                        }
                    }));
                }
                (next, changes)
            })
            .await
            {
                sample = Some(next);
                watched.record(changes);
            }
            deadlines.read(Instant::now(), (read_processes, read_ports));
        }

        watched
            .wait_since(
                deadlines.next().saturating_duration_since(Instant::now()),
                &seen,
                overview_sessions,
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ports_only_tick_reuses_the_previous_process_sample() {
        let start = tokio::time::Instant::now();
        let mut deadlines = Deadlines::new(start);
        let mut tick = |seconds, refresh| {
            let now = start + Duration::from_secs(seconds);
            let reads = deadlines.due(now, refresh);
            deadlines.read(now, reads);
            reads
        };
        assert_eq!(tick(0, false), (true, true));
        assert_eq!(tick(2, false), (true, false));
        assert_eq!(tick(4, false), (true, false));
        assert_eq!(tick(5, false), (false, true));
        assert_eq!(tick(5, true), (true, true));
    }
}
