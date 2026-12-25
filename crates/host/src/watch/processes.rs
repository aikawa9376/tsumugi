//! The processes and listening ports of the sessions shown in the overview,
//! and the ports of every session and terminal while a window lists them all.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::Instant;
use tsumugi_model::Port;
use tsumugi_protocol::{DetailsChange, TreeChange};

use super::Watched;
use crate::ports::web::Verdicts;
use crate::processes::{Process, Sampler, Target};
use crate::work::{Seen, every_port};

const PROCESSES_EVERY: Duration = Duration::from_secs(2);
const PORTS_EVERY: Duration = Duration::from_secs(5);

struct Deadlines {
    processes: Instant,
    interval: Duration,
    ports: Instant,
}

impl Deadlines {
    fn new(now: Instant) -> Self {
        Self {
            processes: now,
            interval: PROCESSES_EVERY,
            ports: now,
        }
    }

    fn due(&self, now: Instant, refresh: bool) -> (bool, bool) {
        (
            refresh || now >= self.processes,
            refresh || now >= self.ports,
        )
    }

    fn read(&mut self, now: Instant, (processes, ports): (bool, bool), refresh: bool, same: bool) {
        if processes {
            self.interval = if refresh || !same {
                PROCESSES_EVERY
            } else {
                (self.interval * 2).min(Duration::from_secs(8))
            };
            self.processes = now + self.interval;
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
    busy: BTreeMap<String, bool>,
}

impl Sample {
    fn unchanged(&self, rows: &[Vec<Process>], busy: &BTreeMap<String, bool>) -> bool {
        fn identity(p: &Process) -> (u32, u64, &str) {
            (p.pid, p.started_secs, &p.command)
        }
        &self.busy == busy
            && self.rows.len() == rows.len()
            && self
                .rows
                .iter()
                .zip(rows)
                .all(|(old, new)| old.iter().map(identity).eq(new.iter().map(identity)))
    }
}

/// The sessions and terminals whose processes and ports are read.
#[derive(Debug, Default, PartialEq)]
struct Wanted {
    read: Vec<Target>,
    shells: Vec<Target>,
    /// The sessions a window shows one of, which lists only its web servers.
    web: Vec<String>,
}

fn wanted(seen: &[Seen]) -> Wanted {
    let shown = || {
        seen.iter()
            .filter(|w| w.sight.details && (w.sight.overview || w.sight.ports))
            .filter_map(|w| Some((&w.sight, w.session.as_ref()?)))
    };
    let read = match seen.iter().find(|w| every_port(&w.sight)) {
        Some(w) => w.port_targets.clone(),
        None => {
            let mut targets: Vec<Target> = Vec::new();
            for (_, session) in shown() {
                if !targets.iter().any(|t| t.id == session.id) {
                    targets.push(session.into());
                }
            }
            targets
        }
    };
    Wanted {
        read,
        shells: seen.first().map(|w| w.shells.clone()).unwrap_or_default(),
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

        if shown.read.is_empty() && shown.shells.is_empty() {
            if sample.is_some() {
                watched.record([TreeChange::ShellActivity {
                    busy: Default::default(),
                }]);
            }
            sample = None;
            tokio::select! {
                _ = Watched::sight_changes(&mut watched.seen, Some(wanted(&seen)), &wanted) => {}
                _ = Watched::raised(&mut watched.again) => {}
            }
            continue;
        }

        let (read_processes, read_ports) = deadlines.due(Instant::now(), refresh);
        let mut same = false;
        if read_processes || read_ports && !shown.read.is_empty() {
            let targets = shown.read.clone();
            let shells = shown.shells.clone();
            let process_ids: Vec<_> = seen
                .iter()
                .filter(|w| w.sight.details && w.sight.overview)
                .filter_map(|w| w.sight.session.clone())
                .collect();
            let mut next: Sample = sample.take().unwrap_or_default();
            if let Ok((next, changes, ports, unchanged)) =
                crate::environment::spawn_blocking(move || {
                    let unchanged = read_processes && {
                        let (rows, busy) = next.sampler.sample_with_shells(&targets, &shells);
                        let same = next.unchanged(&rows, &busy);
                        next.rows = rows;
                        next.busy = busy;
                        same
                    };
                    let mut changes = Vec::new();
                    if read_processes {
                        changes.extend(
                            targets
                                .iter()
                                .zip(&next.rows)
                                .filter(|(t, _)| process_ids.contains(&t.id))
                                .map(|(target, rows)| DetailsChange::Processes {
                                    session: target.id.clone(),
                                    processes: rows.clone(),
                                }),
                        );
                    }
                    let ports: Option<Vec<_>> = (read_ports && !targets.is_empty()).then(|| {
                        let groups = crate::ports::for_groups(&next.rows);
                        targets.into_iter().map(|t| t.id).zip(groups).collect()
                    });
                    (next, changes, ports, unchanged)
                })
                .await
            {
                same = unchanged;
                if read_processes {
                    watched.record([TreeChange::ShellActivity {
                        busy: next.busy.clone(),
                    }]);
                }
                sample = Some(next);
                watched.record(changes);
                if let Some(mut ports) = ports {
                    watched.record_to(listings(ports.clone()), every_port);
                    ports.retain(|(session, _)| shown.web.contains(session));
                    let web = verdicts.web(ports).await;
                    watched.record_to(listings(web), |sight| !every_port(sight));
                }
            }
        }
        deadlines.read(Instant::now(), (read_processes, read_ports), refresh, same);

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
    fn steady_samples_back_off_until_a_change_or_refresh() {
        let start = Instant::now();
        let mut d = Deadlines::new(start);
        let mut tick = |at, refresh, same, delay| {
            let now = start + Duration::from_secs(at);
            let due = d.due(now, refresh);
            assert!(due.0);
            d.read(now, due, refresh, same);
            assert_eq!(d.processes, now + Duration::from_secs(delay));
        };
        tick(0, true, false, 2);
        tick(2, false, true, 4);
        tick(6, false, true, 8);
        tick(14, false, true, 8);
        tick(22, false, false, 2);
        tick(24, false, true, 4);
        tick(25, true, true, 2);
    }

    #[test]
    fn only_identity_and_shell_activity_reset_the_interval() {
        let mut sample = Sample::default();
        let mut row = Process::default();
        sample.rows = vec![vec![row.clone()]];
        row.memory = 100;
        assert!(sample.unchanged(&[vec![row.clone()]], &Default::default()));
        sample.busy.insert("shell".into(), true);
        assert!(!sample.unchanged(&[vec![row.clone()]], &Default::default()));
        row.command = "make".into();
        assert!(!sample.unchanged(&[vec![row]], &sample.busy));
    }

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
        lists.port_targets = ["a", "b"].map(|id| Target::from(&session(id))).into();
        let ids = |seen: &[Seen]| {
            let wanted = wanted(seen);
            let read: Vec<_> = wanted.read.into_iter().map(|t| t.id).collect();
            (read.join(" "), wanted.web.join(" "))
        };
        let one = std::slice::from_ref;
        assert_eq!(ids(one(&shows)), ("a".into(), "a".into()));
        assert_eq!(wanted(&[shows.clone(), shows.clone()]).read.len(), 1);
        assert_eq!(ids(one(&lists)), ("a b".into(), String::new()));
        assert_eq!(ids(&[lists, shows]), ("a b".into(), "a".into()));
    }

    #[test]
    fn shells_alone_need_no_port_list_and_share_a_sample_with_shown_targets() {
        let target = Target::from(&tsumugi_model::testing::shell(7, "/r"));
        let mut seen = Seen {
            shells: vec![target.clone()],
            ..Default::default()
        };
        let only = wanted(std::slice::from_ref(&seen));
        assert!(only.read.is_empty());
        assert_eq!(only.shells, std::slice::from_ref(&target));
        seen.sight.details = true;
        seen.sight.ports = true;
        seen.sight.all_ports = true;
        seen.port_targets.push(target);
        let both = wanted(&[seen]);
        assert_eq!(both.read, both.shells);
        assert_eq!(wanted(&[]), Wanted::default());
    }

    #[test]
    fn a_ports_only_tick_reuses_the_previous_process_sample() {
        let start = tokio::time::Instant::now();
        let mut deadlines = Deadlines::new(start);
        let mut tick = |seconds, refresh| {
            let now = start + Duration::from_secs(seconds);
            let reads = deadlines.due(now, refresh);
            deadlines.read(now, reads, refresh, false);
            reads
        };
        assert_eq!(tick(0, false), (true, true));
        assert_eq!(tick(2, false), (true, false));
        assert_eq!(tick(4, false), (true, false));
        assert_eq!(tick(5, false), (false, true));
        assert_eq!(tick(5, true), (true, true));
    }
}
