//! The processes and listening ports of the sessions shown in the overview.

use std::time::Duration;

use tokio::time::Instant;
use tsumugi_model::Port;
use tsumugi_protocol::DetailsChange;

use super::{Watched, shown_sessions};
use crate::ports::web::Verdicts;
use crate::processes::{Process, Sampler};
use crate::work::{Seen, every_port};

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

/// The sessions whose processes and ports are read.
#[derive(Debug, Default, PartialEq)]
struct Wanted {
    read: Vec<(String, Option<u32>)>,
    /// Those a window shows one of, which lists only its web servers.
    web: Vec<String>,
}

fn wanted(seen: &[Seen]) -> Wanted {
    let shown = || {
        seen.iter()
            .filter(|w| w.sight.details && (w.sight.overview || w.sight.ports))
            .filter_map(|w| Some((&w.sight, w.session.as_ref()?)))
    };
    let read = match seen.iter().find(|w| every_port(&w.sight)) {
        Some(w) => w
            .port_sessions
            .iter()
            .map(|s| (s.id.clone(), s.pid))
            .collect(),
        None => shown().map(|(_, s)| (s.id.clone(), s.pid)).collect(),
    };
    Wanted {
        read,
        web: shown()
            .filter(|(sight, _)| !every_port(sight))
            .map(|(_, s)| s.id.clone())
            .collect(),
    }
}

fn listings(ports: Vec<(String, Vec<Port>)>) -> impl Iterator<Item = DetailsChange> {
    ports
        .into_iter()
        .map(|(session, ports)| DetailsChange::Ports { session, ports })
}

pub(super) async fn watch(mut watched: Watched) {
    let mut sample = None;
    let mut deadlines = Deadlines::new(Instant::now());
    let mut shown = Wanted::default();
    let mut verdicts = Verdicts::default();
    let mut request = watched.read_request();
    loop {
        let seen = watched.seen();
        let current = wanted(&seen);
        let read_request = watched.read_request();
        let refresh = shown != current || request != read_request || sample.is_none();
        shown = current;
        request = read_request;

        if shown.read.is_empty() {
            sample = None;
            tokio::select! {
                _ = Watched::sight_changes(&mut watched.seen, Some(wanted(&seen)), &wanted) => {}
                _ = Watched::raised(&mut watched.again) => {}
            }
            continue;
        }

        let (read_processes, read_ports) = deadlines.due(Instant::now(), refresh);
        if read_processes || read_ports {
            let sessions: Vec<_> = if let Some(w) = seen.iter().find(|w| every_port(&w.sight)) {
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
            if let Ok((next, changes, ports)) = crate::environment::spawn_blocking(move || {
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
                let ports: Option<Vec<_>> = read_ports.then(|| {
                    let groups = crate::ports::for_sessions(&next.rows);
                    sessions.into_iter().map(|s| s.id).zip(groups).collect()
                });
                (next, changes, ports)
            })
            .await
            {
                sample = Some(next);
                watched.record(changes);
                if let Some(mut ports) = ports {
                    watched.record_to(listings(ports.clone()), every_port);
                    ports.retain(|(session, _)| shown.web.contains(session));
                    let web = verdicts.web(ports).await;
                    watched.record_to(listings(web), |sight| !every_port(sight));
                }
            }
            deadlines.read(Instant::now(), (read_processes, read_ports));
        }

        watched
            .wait_since(
                deadlines.next().saturating_duration_since(Instant::now()),
                &seen,
                wanted,
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sessions_a_window_shows_are_read_for_their_web_servers() {
        let session = |id: &str| tsumugi_model::testing::session(id).build();
        let shows = Seen {
            sight: tsumugi_protocol::Sight {
                details: true,
                ports: true,
                ..Default::default()
            },
            session: Some(session("a")),
            ..Default::default()
        };
        let mut lists = shows.clone();
        lists.sight.all_ports = true;
        lists.port_sessions = vec![session("a"), session("b")];
        let ids = |seen: &[Seen]| {
            let wanted = wanted(seen);
            let read: Vec<_> = wanted.read.into_iter().map(|(id, _)| id).collect();
            (read.join(" "), wanted.web.join(" "))
        };
        let one = std::slice::from_ref;
        assert_eq!(ids(one(&shows)), ("a".into(), "a".into()));
        assert_eq!(ids(one(&lists)), ("a b".into(), String::new()));
        assert_eq!(ids(&[lists, shows]), ("a b".into(), "a".into()));
    }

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
