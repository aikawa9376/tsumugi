//! How much of the account's usage limits is left, for the foot of the
//! details panel and the agents an environment's details list: asked of
//! each account shown while the panel is open, and each a start waits to be
//! judged by, again once the answer has aged.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tsumugi_agents::claude::usage::Fresh;
use tsumugi_model::Agent;
use tsumugi_model::profile::AgentProfile;
use tsumugi_protocol::{Account, DetailsChange, Sight};

use super::{Watched, distinct};

pub(super) async fn watch(mut watched: Watched) {
    // By the login, which is the account the limits are of, so a login both
    // a session and the environment's agents show is asked once.
    let mut fresh = HashMap::<Account, Fresh>::new();
    let readings = watched.usage_readings();
    readings.begin();
    loop {
        let settings = crate::settings::current();
        let profiles = &settings.profiles;
        let mut shown = wanted(&watched.sights(), profiles, |agent| {
            tsumugi_agents::adapter(agent).capabilities().usage_limits
        });
        for s in watched.host().work().tree().sessions() {
            let a = Account {
                agent: s.agent,
                home: s.home.clone(),
            };
            if s.rest.is_none()
                && s.delegation.is_some()
                && tsumugi_agents::adapter(s.agent).capabilities().usage_limits
                && polled(profiles, &a)
                && !shown.contains(&a)
            {
                shown.push(a);
            }
        }
        for account in readings.wanted(Instant::now()) {
            if !shown.contains(&account) {
                shown.push(account);
            }
        }
        // Each login is read at once beside the others, and told as soon as
        // it is read, so a slow agent holds back only its own numbers.
        let mut probes = tokio::task::JoinSet::new();
        let mut ready = Vec::new();
        for account in shown {
            let held = fresh.entry(account.clone()).or_default();
            if !held.want(Instant::now()) {
                ready.push(account);
                continue;
            }
            match super::asked_in(&watched.seen(), account.agent, account.home.as_deref()).await {
                Some(context) => {
                    let probe =
                        tsumugi_agents::adapter(account.agent).usage(context, crate::paths::home());
                    probes.spawn(async move { (account, probe.await) });
                }
                None => {
                    held.settle(Instant::now(), None);
                    record(&mut watched, &account, None).await;
                    judge(&watched, &readings, &account, None);
                    ready.push(account);
                }
            }
        }
        for account in ready {
            tell(&mut watched, &fresh, account);
        }
        while let Some(Ok((account, got))) = probes.join_next().await {
            record(&mut watched, &account, got.clone()).await;
            judge(&watched, &readings, &account, got.clone());
            if let Some(held) = fresh.get_mut(&account) {
                held.settle(Instant::now(), got);
            }
            tell(&mut watched, &fresh, account);
        }
        tokio::select! {
            () = watched.wait(Duration::from_secs(30), |seen| {
                seen.iter()
                    .map(|s| (s.sight.details, s.sight.agents, s.sight.usage.clone()))
                    .collect::<Vec<_>>()
            }) => {}
            () = readings.asked() => {}
        }
    }
}

/// Keep what was read of `account` for the starts judged by it, and have the
/// queue looked at again when one waited for it.
fn judge(
    watched: &Watched,
    readings: &crate::usage_guard::Readings,
    account: &Account,
    limits: Option<Vec<tsumugi_model::usage::Limit>>,
) {
    if readings.settle(account, Instant::now(), limits) {
        watched.relist();
    }
}

/// Record what is known of `account`'s limits: its numbers, or that they
/// could not be read.
fn tell(watched: &mut Watched, fresh: &HashMap<Account, Fresh>, account: Account) {
    let Some(held) = fresh.get(&account) else {
        return;
    };
    if let Some(limits) = held.get().filter(|_| !held.failed()) {
        watched.record([DetailsChange::Usage {
            account,
            limits: limits.to_vec(),
        }]);
    } else if held.failed() {
        watched.record([DetailsChange::UsageUnavailable { account }]);
    }
}

/// The accounts whose usage `sights` want read, each once: the one an open
/// details panel shows, and, while a window lists the environment's agents,
/// the login of each of `profiles` whose agent is `limited`, having usage
/// limits to tell. A login none of whose profiles polls is never read.
fn wanted(
    sights: &[Sight],
    profiles: &[AgentProfile],
    limited: impl Fn(Agent) -> bool,
) -> Vec<Account> {
    let mut found = distinct(sights, |s| s.usage.clone().filter(|_| s.details));
    found.retain(|account| polled(profiles, account));
    if sights.iter().any(|s| s.agents) {
        let logins = profiles
            .iter()
            .filter(|p| p.poll_usage && limited(p.agent()))
            .map(|p| Account {
                agent: p.agent(),
                home: p.home.clone(),
            });
        for account in logins {
            if !found.contains(&account) {
                found.push(account);
            }
        }
    }
    found
}

/// Whether `account` may be asked: some profile of its login polls, or none
/// is of it.
pub(crate) fn polled(profiles: &[AgentProfile], account: &Account) -> bool {
    let mut of = profiles
        .iter()
        .filter(|p| p.agent() == account.agent && p.home == account.home)
        .peekable();
    of.peek().is_none() || of.any(|p| p.poll_usage)
}

async fn record(
    watched: &mut Watched,
    account: &Account,
    limits: Option<Vec<tsumugi_model::usage::Limit>>,
) {
    use crate::delegation::{app, store::history};
    let a = account.clone();
    let settings = crate::settings::current();
    let keep = settings
        .governor
        .usage_guard
        .session_min_left_pct_for(account.agent);
    let report = app::with_store(&app::root(), move |db| {
        db.read_usage(&a, limits.as_deref().unwrap_or_default())?;
        db.usage_report(&a, history::since(14), keep)
    })
    .await;
    let report = match report {
        Ok(r) => r,
        Err(error) => {
            tracing::warn!(%error,"cannot record account usage");
            return;
        }
    };
    for profile in settings
        .profiles
        .iter()
        .filter(|p| p.agent() == account.agent && p.home == account.home)
    {
        let estimate = report.summary(profile);
        watched.record([DetailsChange::UsageEstimate {
            profile: profile.id.to_string(),
            estimate,
        }]);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn profile(id: &str, agent: Agent, home: Option<&str>) -> AgentProfile {
        AgentProfile {
            id: id.parse().unwrap(),
            home: home.map(PathBuf::from),
            ..AgentProfile::builtin(agent)
        }
    }

    fn account(agent: Agent, home: Option<&str>) -> Account {
        Account {
            agent,
            home: home.map(PathBuf::from),
        }
    }

    fn profiles() -> Vec<AgentProfile> {
        vec![
            profile("claude", Agent::Claude, None),
            profile("claude-work", Agent::Claude, Some("/p/claude-work")),
            profile("claude-same", Agent::Claude, Some("/p/claude-work")),
            profile("pi", Agent::Pi, None),
        ]
    }

    fn limited(agent: Agent) -> bool {
        agent == Agent::Claude
    }

    #[test]
    fn only_the_account_an_open_panel_shows_is_read_while_no_window_lists_the_agents() {
        let shown = Sight {
            details: true,
            usage: Some(account(Agent::Codex, None)),
            ..Sight::default()
        };
        let closed = Sight {
            details: false,
            usage: Some(account(Agent::Claude, None)),
            ..Sight::default()
        };
        assert_eq!(
            wanted(&[shown, closed], &profiles(), limited),
            [account(Agent::Codex, None)]
        );
    }

    #[test]
    fn listing_the_agents_reads_each_login_of_a_profile_whose_agent_has_limits_once() {
        let listing = Sight {
            details: true,
            agents: true,
            usage: Some(account(Agent::Claude, None)),
            ..Sight::default()
        };
        assert_eq!(
            wanted(&[listing], &profiles(), limited),
            [
                account(Agent::Claude, None),
                account(Agent::Claude, Some("/p/claude-work")),
            ]
        );
    }

    #[test]
    fn a_login_whose_profiles_all_stopped_polling_is_never_asked() {
        let mut profiles = profiles();
        // `claude-work` and `claude-same` share one login: one that still
        // polls keeps it asked, both off stop it.
        profiles[1].poll_usage = false;
        let listing = Sight {
            details: true,
            agents: true,
            usage: Some(account(Agent::Claude, Some("/p/claude-work"))),
            ..Sight::default()
        };
        assert_eq!(
            wanted(std::slice::from_ref(&listing), &profiles, limited),
            [
                account(Agent::Claude, Some("/p/claude-work")),
                account(Agent::Claude, None),
            ]
        );
        profiles[2].poll_usage = false;
        assert_eq!(
            wanted(&[listing], &profiles, limited),
            [account(Agent::Claude, None)]
        );
    }

    #[test]
    fn nothing_is_read_for_a_window_that_shows_no_usage_and_lists_no_agents() {
        assert!(wanted(&[Sight::default()], &profiles(), limited).is_empty());
    }
}
