//! The whole machine's usage, for the foot of the details panel.

use std::time::Duration;

use tsumugi_protocol::{DetailsChange, HostProcessUsage, ProcessCount, Sight};
use tsumugi_sys::spawned::{self, Kind};

use super::{Seen, Watched};
use crate::settings::UsageSettings;
use crate::system_usage::Sampler;

/// How often the machine is sampled while some window shows its usage.
const SAMPLING: Duration = Duration::from_secs(2);

/// How long to sleep while nothing is sampled: the windows waking it as one
/// opens the details, this only catches a change of the host's own settings.
const IDLE: Duration = Duration::from_secs(30);

pub(super) async fn watch(mut watched: Watched) {
    let mut sampler = Sampler::default();
    loop {
        let (settings, processes) = demand(&watched.sights(), crate::settings::current().usage);
        if settings.any() {
            let sampled = crate::environment::spawn_blocking(move || {
                let usage = sampler.sample(settings);
                (sampler, usage)
            })
            .await;
            match sampled {
                Ok((next, mut usage)) => {
                    sampler = next;
                    #[cfg(not(target_os = "linux"))]
                    if settings.gpu {
                        let gpu = crate::system_usage::gpu_usage().await;
                        usage.gpu = gpu.used;
                        usage.gpu_note = gpu.note;
                    }
                    if processes {
                        usage.host_processes = Some(process_usage(&watched));
                    }
                    watched.record([DetailsChange::System { usage }]);
                }
                Err(_) => sampler = Sampler::default(),
            }
        } else if processes {
            let usage = tsumugi_protocol::SystemUsage {
                host_processes: Some(process_usage(&watched)),
                ..Default::default()
            };
            watched.record([DetailsChange::System { usage }]);
        }
        watched
            .wait(gap(settings, processes), |seen| {
                demand(&sights(seen), crate::settings::current().usage)
            })
            .await;
    }
}

fn demand(sights: &[Sight], own: UsageSettings) -> (UsageSettings, bool) {
    (
        sampled(sights, own),
        sights.iter().any(|s| s.details && s.host_processes),
    )
}

fn process_usage(watched: &Watched) -> HostProcessUsage {
    let idle_secs = watched
        .host()
        .idle_since
        .map(|since| since.elapsed().as_secs());
    let counts = spawned::reading();
    HostProcessUsage {
        idle_secs,
        idle_warning: warns(idle_secs, &counts.map(|(kind, recent, _)| (kind, recent))),
        cpu_us: spawned::child_cpu_us(),
        counts: counts
            .into_iter()
            .filter(|(_, _, total)| *total > 0)
            .map(|(kind, recent, total)| ProcessCount {
                kind: kind.name().into(),
                recent,
                total,
            })
            .collect(),
    }
}

fn warns(idle: Option<u64>, counts: &[(Kind, u64)]) -> bool {
    idle.is_some_and(|secs| secs >= 60)
        && (counts
            .iter()
            .any(|&(kind, recent)| kind != Kind::Other && recent >= 20)
            || counts.iter().map(|&(_, recent)| recent).sum::<u64>() >= 60)
}

fn sights(seen: &[Seen]) -> Vec<Sight> {
    seen.iter().map(|s| s.sight.clone()).collect()
}

/// How long to wait before looking again when `settings` were sampled.
fn gap(settings: UsageSettings, processes: bool) -> Duration {
    if processes || settings.any() {
        SAMPLING
    } else {
        IDLE
    }
}

/// What to sample for `sights`: every resource a window with the details
/// open shows, `own` standing for those of a window that does not say.
fn sampled(sights: &[Sight], own: UsageSettings) -> UsageSettings {
    sights
        .iter()
        .filter(|s| s.details)
        .map(|s| s.system.unwrap_or(own))
        .fold(UsageSettings::NONE, UsageSettings::or)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only_memory() -> UsageSettings {
        UsageSettings {
            memory: true,
            ..UsageSettings::NONE
        }
    }

    #[test]
    fn the_machine_is_not_looked_at_every_beat_while_nothing_is_sampled() {
        assert_eq!(gap(UsageSettings::NONE, true), SAMPLING);
        assert_eq!(gap(only_memory(), false), SAMPLING);
        assert!(gap(UsageSettings::NONE, false) > SAMPLING);
    }

    #[test]
    fn process_demand_wakes_only_for_open_details_and_keeps_meters_off() {
        let mut sight = Sight {
            host_processes: true,
            system: Some(UsageSettings::NONE),
            ..Default::default()
        };
        assert_eq!(
            demand(&[sight.clone()], only_memory()),
            (UsageSettings::NONE, false)
        );
        sight.details = true;
        assert_eq!(demand(&[sight], only_memory()), (UsageSettings::NONE, true));
    }

    #[test]
    fn nothing_is_sampled_while_no_window_shows_the_details() {
        let closed = Sight {
            system: Some(UsageSettings::default()),
            ..Sight::default()
        };
        assert_eq!(
            sampled(&[closed], UsageSettings::default()),
            UsageSettings::NONE
        );
    }

    #[test]
    fn what_a_window_shows_is_sampled_whatever_the_host_s_own_settings_say() {
        let shown = Sight {
            details: true,
            system: Some(UsageSettings::default()),
            ..Sight::default()
        };
        assert_eq!(
            sampled(&[shown], UsageSettings::NONE),
            UsageSettings::default()
        );
    }

    #[test]
    fn every_resource_some_window_shows_is_sampled_and_the_host_s_own_stand_for_a_window_that_does_not_say()
     {
        let cpu = Sight {
            details: true,
            system: Some(UsageSettings {
                cpu: true,
                ..UsageSettings::NONE
            }),
            ..Sight::default()
        };
        let silent = Sight {
            details: true,
            ..Sight::default()
        };
        assert_eq!(
            sampled(&[cpu, silent], only_memory()),
            UsageSettings {
                cpu: true,
                memory: true,
                ..UsageSettings::NONE
            }
        );
    }

    #[test]
    fn frequent_launches_warn_only_after_a_full_idle_minute() {
        let warning = |idle, git, other| warns(idle, &[(Kind::Git, git), (Kind::Other, other)]);
        assert!(!warning(None, 60, 0));
        assert!(!warning(Some(59), 20, 0));
        assert!(warning(Some(60), 20, 0));
        assert!(!warning(Some(60), 0, 30));
        assert!(!warning(Some(60), 19, 40));
        assert!(warning(Some(60), 19, 41));
    }
}
