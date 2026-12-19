//! The whole machine's usage, for the foot of the details panel.

use std::time::Duration;

use tsumugi_protocol::{DetailsChange, Sight};

use super::{Seen, Watched};
use crate::settings::UsageSettings;
use crate::system_usage::{Sampler, gpu_usage};

/// How often the machine is sampled while some window shows its usage.
const SAMPLING: Duration = Duration::from_secs(2);

/// How long to sleep while nothing is sampled: the windows waking it as one
/// opens the details, this only catches a change of the host's own settings.
const IDLE: Duration = Duration::from_secs(30);

pub(super) async fn watch(mut watched: Watched) {
    let mut sampler = Sampler::default();
    loop {
        let settings = sampled(&watched.sights(), crate::settings::current().usage);
        if settings.any() {
            let sampled = crate::environment::spawn_blocking(move || {
                let usage = sampler.sample(settings);
                (sampler, usage)
            })
            .await;
            match sampled {
                Ok((next, mut usage)) => {
                    sampler = next;
                    if settings.gpu {
                        let gpu = gpu_usage().await;
                        usage.gpu = gpu.used;
                        usage.gpu_note = gpu.note;
                    }
                    watched.record([DetailsChange::System { usage }]);
                }
                Err(_) => sampler = Sampler::default(),
            }
        }
        watched
            .wait(gap(settings), |seen| {
                sampled(&sights(seen), crate::settings::current().usage)
            })
            .await;
    }
}

fn sights(seen: &[Seen]) -> Vec<Sight> {
    seen.iter().map(|s| s.sight.clone()).collect()
}

/// How long to wait before looking again when `settings` were sampled.
fn gap(settings: UsageSettings) -> Duration {
    if settings.any() { SAMPLING } else { IDLE }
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
        assert_eq!(gap(only_memory()), SAMPLING);
        assert!(gap(UsageSettings::NONE) > SAMPLING);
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
}
