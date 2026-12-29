//! What the Overview shows of the work machine's resources and of each agent
//! profile's usage limits.

use std::collections::{BTreeMap, BTreeSet};

use tsumugi_model::profile::LoginStanding;
use tsumugi_model::usage::{Limit, Severity, ShownLimits, Window};
use tsumugi_protocol::{Account, UsageProfile, WorkSnapshot};

use crate::settings::MachineUsageLimits;

/// The share of a limit used from which it is warned of, as the details
/// panel warns.
const WARN_AT: u32 = 80;

/// How near a limit is to being used up, for the colour of its bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LimitTone {
    Normal,
    Warning,
    Critical,
}

/// One limit of an account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UsageLimit {
    pub label: String,
    /// How much is used, from 0 to 100; 0 once the limit has reset.
    pub used: u32,
    /// When the window starts again, in milliseconds since the Unix epoch;
    /// none once it has, or when the agent does not say.
    pub resets_ms: Option<u64>,
    /// Whether the window started again since the limits were read.
    pub reset: bool,
    pub tone: LimitTone,
}

/// The limits last read of one login, as the work host keeps them.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AccountUsage {
    /// The agent's key, which a profile of the agent names it by.
    pub agent: String,
    /// The folder of a profile's own the login is kept in; none for the
    /// agent's own environment.
    pub home: Option<String>,
    /// The limits as read, which their reset time has not yet been applied to.
    pub limits: Vec<RawLimit>,
    /// The last ask of the login's limits got no answer.
    pub unavailable: bool,
    pub estimates: std::collections::HashMap<String, String>,
}

/// The login a session runs in, which its details sheet shows the usage of.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionAccount {
    /// The agent's key, which a profile of the agent names it by.
    pub agent: String,
    /// The folder of a profile's own the login is kept in; none for the
    /// agent's own environment.
    pub home: Option<String>,
}

impl From<Account> for SessionAccount {
    fn from(account: Account) -> Self {
        Self {
            agent: account.agent.key().into(),
            home: account.home.map(|h| h.to_string_lossy().into_owned()),
        }
    }
}

/// One resource of the work machine and its latest reading, when available.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SystemResource {
    pub label: String,
    /// The share used in percent.
    pub used: Option<f32>,
    pub note: String,
}

/// The resource readings in the work, once the host has sampled them.
pub fn system_resources(work: &WorkSnapshot) -> Option<Vec<SystemResource>> {
    let usage = work.details.system.as_ref()?;
    Some(
        [
            ("CPU", usage.cpu, &usage.cpu_note),
            ("GPU", usage.gpu, &usage.gpu_note),
            ("Memory", usage.memory, &usage.memory_note),
            ("Storage", usage.storage, &usage.storage_note),
        ]
        .into_iter()
        .map(|(label, used, note)| SystemResource {
            label: label.into(),
            used,
            note: note.clone(),
        })
        .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LimitKind {
    Session,
    Week,
    Other,
}

impl LimitKind {
    fn window(self) -> Window {
        match self {
            Self::Session => Window::Session,
            Self::Week => Window::Week,
            Self::Other => Window::Other(String::new()),
        }
    }
}

impl From<ShownLimits> for MachineUsageLimits {
    fn from(shown: ShownLimits) -> Self {
        Self {
            session: shown.session,
            week: shown.week,
            models: shown.models,
        }
    }
}

impl From<MachineUsageLimits> for ShownLimits {
    fn from(shown: MachineUsageLimits) -> Self {
        Self {
            session: shown.session,
            week: shown.week,
            models: shown.models,
        }
    }
}

/// A limit as the agent reported it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RawLimit {
    pub kind: LimitKind,
    pub label: String,
    pub percent: f64,
    pub resets_ms: Option<u64>,
    pub critical: bool,
    pub warning: bool,
}

/// A profile of the work machine whose agent has usage limits.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UsageProfileEntry {
    pub id: String,
    pub name: String,
    /// The agent as it is named to the user.
    pub agent: String,
    /// The agent's key, which an account names it by.
    pub agent_key: String,
    pub home: Option<String>,
    pub default: bool,
    pub poll_usage: bool,
    pub logged_out: bool,
    pub usage_limits: MachineUsageLimits,
}

impl From<UsageProfile> for UsageProfileEntry {
    fn from(profile: UsageProfile) -> Self {
        Self {
            id: profile.id.to_string(),
            name: profile.name,
            agent: profile.account.agent.label().into(),
            agent_key: profile.account.agent.key().into(),
            home: profile
                .account
                .home
                .map(|h| h.to_string_lossy().into_owned()),
            default: profile.default,
            poll_usage: profile.poll_usage,
            logged_out: profile.standing == LoginStanding::LoggedOut,
            usage_limits: profile.usage_limits.into(),
        }
    }
}

/// How far a profile's usage is known, so that a number is never mistaken
/// for the lack of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UsageState {
    Hidden,
    NotPolled,
    NotSignedIn,
    Unavailable,
    Waiting,
    Limits,
}

/// One profile with its usage, as the Overview lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProfileUsage {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub agent_key: String,
    pub default: bool,
    pub state: UsageState,
    pub limits: Vec<UsageLimit>,
    pub estimate: Option<String>,
}

impl ProfileUsage {
    /// The most used of its limits; none without numbers.
    fn tightest(&self) -> Option<u32> {
        self.limits.iter().map(|l| l.used).max()
    }
}

/// The limits the work holds, by login.
pub fn accounts(work: &WorkSnapshot) -> Vec<AccountUsage> {
    let details = &work.details;
    let mut known: BTreeMap<&Account, AccountUsage> = BTreeMap::new();
    for (account, limits) in &details.usage {
        known.insert(
            account,
            AccountUsage {
                agent: account.agent.key().into(),
                home: account
                    .home
                    .as_ref()
                    .map(|h| h.to_string_lossy().into_owned()),
                limits: limits.iter().map(raw).collect(),
                unavailable: false,
                estimates: details
                    .estimates
                    .iter()
                    .filter_map(|(id, e)| {
                        Some((id.clone(), e.line(tsumugi_model::time::now_ms())?))
                    })
                    .collect(),
            },
        );
    }
    let failed: BTreeSet<&Account> = details.unavailable.iter().collect();
    for account in failed {
        known
            .entry(account)
            .or_insert_with(|| AccountUsage {
                agent: account.agent.key().into(),
                home: account
                    .home
                    .as_ref()
                    .map(|h| h.to_string_lossy().into_owned()),
                limits: Vec::new(),
                unavailable: true,
                estimates: Default::default(),
            })
            .unavailable = true;
    }
    known.into_values().collect()
}

fn raw(limit: &Limit) -> RawLimit {
    let (kind, label) = match &limit.window {
        Window::Session => (LimitKind::Session, "Session".to_string()),
        Window::Week => (LimitKind::Week, "Week".to_string()),
        Window::WeekOf(name) => (LimitKind::Other, format!("Week · {name}")),
        Window::Other(kind) => (LimitKind::Other, kind.replace('_', " ")),
    };
    RawLimit {
        kind,
        label,
        percent: limit.percent,
        resets_ms: limit.resets_ms,
        critical: limit.severity == Severity::Critical,
        warning: limit.severity == Severity::Warning,
    }
}

fn limit(raw: &RawLimit, now_ms: u64) -> UsageLimit {
    let reset = raw.resets_ms.is_some_and(|at| at <= now_ms);
    let used = if reset {
        0
    } else {
        (raw.percent.max(0.0).round() as u32).min(100)
    };
    let tone = if raw.critical && !reset {
        LimitTone::Critical
    } else if (raw.warning || used >= WARN_AT) && !reset {
        LimitTone::Warning
    } else {
        LimitTone::Normal
    };
    UsageLimit {
        label: raw.label.clone(),
        used,
        resets_ms: raw.resets_ms.filter(|_| !reset),
        reset,
        tone,
    }
}

/// Each of `profiles` with what is known of its login's usage at `now_ms`
/// since the Unix epoch: the profile with the tightest limit first, and those
/// without numbers after, each in the order the profiles come.
#[uniffi::export]
pub fn profile_usage(
    profiles: Vec<UsageProfileEntry>,
    accounts: Vec<AccountUsage>,
    now_ms: u64,
) -> Vec<ProfileUsage> {
    let mut rows: Vec<ProfileUsage> = profiles
        .into_iter()
        .map(|p| {
            let account = accounts
                .iter()
                .find(|a| a.agent == p.agent_key && a.home == p.home);
            let shown = ShownLimits::from(p.usage_limits);
            let state = if !shown.any() {
                UsageState::Hidden
            } else if !p.poll_usage {
                UsageState::NotPolled
            } else if p.logged_out {
                UsageState::NotSignedIn
            } else if account.is_some_and(|a| a.unavailable) {
                UsageState::Unavailable
            } else if account.is_some() {
                UsageState::Limits
            } else {
                UsageState::Waiting
            };
            let limits = account
                .filter(|_| state == UsageState::Limits)
                .map(|a| {
                    a.limits
                        .iter()
                        .filter(|l| shown.includes(&l.kind.window()))
                        .map(|l| limit(l, now_ms))
                        .collect()
                })
                .unwrap_or_default();
            ProfileUsage {
                estimate: account
                    .filter(|_| state == UsageState::Limits)
                    .and_then(|a| a.estimates.get(&p.id).cloned()),
                id: p.id,
                name: p.name,
                agent: p.agent,
                agent_key: p.agent_key,
                default: p.default,
                state,
                limits,
            }
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.tightest()));
    rows
}

#[test]
fn usage_rows_show_only_their_profile_estimate() {
    let mut work = WorkSnapshot::default();
    let a = Account {
        agent: tsumugi_model::Agent::Claude,
        home: None,
    };
    work.details.usage.insert(a, vec![]);
    work.details.estimates.insert(
        "work".into(),
        tsumugi_protocol::UsageEstimate {
            model: "astra".into(),
            effort: None,
            cost: 23.,
            left: 2,
            resets_ms: None,
        },
    );
    let entry = UsageProfileEntry {
        id: "work".into(),
        name: "Work".into(),
        agent: "Claude".into(),
        agent_key: "claude".into(),
        home: None,
        default: false,
        poll_usage: true,
        logged_out: false,
        usage_limits: ShownLimits::ALL.into(),
    };
    assert_eq!(
        profile_usage(vec![entry], accounts(&work), 0)[0]
            .estimate
            .as_deref(),
        Some("~23%/run · ~2 left (astra)")
    );
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Agent;
    use tsumugi_protocol::DetailsChange;

    use super::*;

    fn profile(id: &str, agent: Agent, home: Option<&str>) -> UsageProfileEntry {
        UsageProfileEntry {
            id: id.into(),
            name: id.into(),
            agent: agent.label().into(),
            agent_key: agent.key().into(),
            home: home.map(Into::into),
            default: false,
            poll_usage: true,
            logged_out: false,
            usage_limits: ShownLimits::ALL.into(),
        }
    }

    fn account(agent: Agent, home: Option<&str>, limits: &[(&str, f64)]) -> AccountUsage {
        AccountUsage {
            agent: agent.key().into(),
            home: home.map(Into::into),
            limits: limits
                .iter()
                .map(|(label, percent)| RawLimit {
                    label: (*label).into(),
                    kind: match *label {
                        "Session" => LimitKind::Session,
                        "Week" => LimitKind::Week,
                        _ => LimitKind::Other,
                    },
                    percent: *percent,
                    resets_ms: None,
                    critical: false,
                    warning: false,
                })
                .collect(),
            unavailable: false,
            estimates: Default::default(),
        }
    }

    fn ids(rows: &[ProfileUsage]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn the_login_nearest_its_limits_comes_first_and_those_without_numbers_after() {
        let profiles = vec![
            profile("unread", Agent::Codex, None),
            profile("low", Agent::Claude, None),
            profile("high", Agent::Claude, Some("/p/w")),
        ];
        let accounts = vec![
            account(Agent::Claude, None, &[("Session", 10.0), ("Week", 30.0)]),
            account(
                Agent::Claude,
                Some("/p/w"),
                &[("Session", 20.0), ("Week", 91.0)],
            ),
        ];
        let rows = profile_usage(profiles, accounts, 0);
        assert_eq!(ids(&rows), ["high", "low", "unread"]);
        assert_eq!(rows[2].state, UsageState::Waiting);
        let keys: Vec<&str> = rows.iter().map(|r| r.agent_key.as_str()).collect();
        assert_eq!(keys, ["claude", "claude", "codex"]);
    }

    #[test]
    fn a_profile_signed_out_not_polled_unread_or_failed_says_so_in_place_of_numbers() {
        let mut out = profile("out", Agent::Claude, None);
        out.logged_out = true;
        let mut off = profile("off", Agent::Claude, Some("/off"));
        off.poll_usage = false;
        let failed = profile("failed", Agent::Codex, Some("/failed"));
        let waiting = profile("waiting", Agent::Codex, Some("/waiting"));
        let ok = profile("ok", Agent::Claude, Some("/ok"));
        let mut gone = account(Agent::Codex, Some("/failed"), &[]);
        gone.unavailable = true;
        let accounts = vec![
            // Numbers last read do not outlast the login being signed out or
            // the profile no longer polling.
            account(Agent::Claude, None, &[("Week", 95.0)]),
            account(Agent::Claude, Some("/off"), &[("Week", 95.0)]),
            gone,
            account(Agent::Claude, Some("/ok"), &[("Week", 5.0)]),
        ];
        let rows = profile_usage(vec![out, off, failed, waiting, ok], accounts, 0);
        let states: Vec<_> = rows.iter().map(|r| (r.id.as_str(), r.state)).collect();
        assert_eq!(
            states,
            [
                ("ok", UsageState::Limits),
                ("out", UsageState::NotSignedIn),
                ("off", UsageState::NotPolled),
                ("failed", UsageState::Unavailable),
                ("waiting", UsageState::Waiting),
            ]
        );
        assert!(rows.iter().skip(1).all(|r| r.limits.is_empty()));
    }

    #[test]
    fn a_failed_ask_after_numbers_were_read_is_unavailable_and_a_later_answer_clears_it() {
        let account = Account {
            agent: Agent::Claude,
            home: None,
        };
        let mut work = WorkSnapshot::default();
        work.details.apply(DetailsChange::Usage {
            account: account.clone(),
            limits: vec![],
        });
        work.details.apply(DetailsChange::UsageUnavailable {
            account: account.clone(),
        });
        let held = accounts(&work);
        assert!(held[0].unavailable);
        work.details.apply(DetailsChange::Usage {
            account,
            limits: vec![Limit {
                window: Window::Session,
                percent: 12.4,
                resets_ms: Some(9),
                severity: Severity::Normal,
            }],
        });
        let held = accounts(&work);
        assert!(!held[0].unavailable);
        assert_eq!(held[0].limits[0].label, "Session");
        assert_eq!(held[0].home, None);
    }

    #[test]
    fn a_limit_past_its_reset_is_shown_as_reset_and_one_not_yet_keeps_its_time() {
        let mut held = account(Agent::Claude, None, &[("Session", 99.0), ("Week", 40.0)]);
        held.limits[0].resets_ms = Some(1_000);
        held.limits[0].critical = true;
        held.limits[1].resets_ms = Some(9_000);
        let rows = profile_usage(vec![profile("p", Agent::Claude, None)], vec![held], 5_000);
        let [session, week] = &rows[0].limits[..] else {
            panic!("two limits")
        };
        assert_eq!(
            (session.used, session.reset, session.resets_ms),
            (0, true, None)
        );
        assert_eq!(session.tone, LimitTone::Normal);
        assert_eq!(
            (week.used, week.reset, week.resets_ms),
            (40, false, Some(9_000))
        );
    }

    #[test]
    fn a_limit_is_toned_by_its_severity_and_by_being_high() {
        let mut held = account(
            Agent::Claude,
            None,
            &[
                ("a", 10.0),
                ("b", 79.6),
                ("c", 50.0),
                ("d", 100.4),
                ("e", 250.0),
            ],
        );
        held.limits[2].warning = true;
        held.limits[3].critical = true;
        let rows = profile_usage(vec![profile("p", Agent::Claude, None)], vec![held], 0);
        let tones: Vec<_> = rows[0].limits.iter().map(|l| (l.used, l.tone)).collect();
        assert_eq!(
            tones,
            [
                (10, LimitTone::Normal),
                (80, LimitTone::Warning),
                (50, LimitTone::Warning),
                (100, LimitTone::Critical),
                // A limit passed is not drawn beyond a full bar.
                (100, LimitTone::Warning),
            ]
        );
    }

    #[test]
    fn shared_limits_are_filtered_and_ranked_again_on_each_profile_read() {
        let mut held = account(Agent::Claude, None, &[]);
        held.limits = [
            Window::Session,
            Window::Week,
            Window::WeekOf("opus".into()),
            Window::Other("credits".into()),
        ]
        .into_iter()
        .zip([20., 30., 95., 99.])
        .map(|(window, percent)| {
            raw(&Limit {
                window,
                percent,
                resets_ms: None,
                severity: Severity::Normal,
            })
        })
        .collect();
        let mut p = profile("work", Agent::Claude, None);
        p.usage_limits.models = false;
        let rows = profile_usage(
            vec![p.clone(), profile("all", Agent::Claude, None)],
            vec![held.clone()],
            0,
        );
        assert_eq!(ids(&rows), ["all", "work"]);
        assert_eq!(rows[0].limits.len(), 4);
        assert_eq!(
            rows[1]
                .limits
                .iter()
                .map(|l| l.label.as_str())
                .collect::<Vec<_>>(),
            ["Session", "Week"]
        );
        assert!(rows[1].limits.iter().all(|l| l.tone == LimitTone::Normal));

        p.usage_limits.session = false;
        p.usage_limits.week = false;
        held.estimates.insert(p.id.clone(), "estimate".into());
        let rows = profile_usage(vec![p], vec![held], 0);
        assert_eq!(rows[0].state, UsageState::Hidden);
        assert!(rows[0].limits.is_empty() && rows[0].estimate.is_none());
    }

    #[test]
    fn profiles_sharing_a_login_show_the_same_limits_and_other_logins_do_not() {
        let accounts = vec![account(Agent::Claude, Some("/p/w"), &[("Week", 61.0)])];
        let rows = profile_usage(
            vec![
                profile("a", Agent::Claude, Some("/p/w")),
                profile("b", Agent::Claude, Some("/p/w")),
                profile("c", Agent::Claude, None),
                profile("d", Agent::Codex, Some("/p/w")),
            ],
            accounts,
            0,
        );
        let used = |id: &str| {
            rows.iter()
                .find(|r| r.id == id)
                .unwrap()
                .limits
                .first()
                .map(|l| l.used)
        };
        assert_eq!((used("a"), used("b")), (Some(61), Some(61)));
        assert_eq!((used("c"), used("d")), (None, None));
    }

    #[test]
    fn a_profile_is_listed_by_what_the_work_host_told_of_it() {
        let told = UsageProfile {
            id: "claude-work".parse().unwrap(),
            name: "Claude Work".into(),
            default: true,
            account: Account {
                agent: Agent::Claude,
                home: Some("/p/w".into()),
            },
            poll_usage: true,
            standing: LoginStanding::LoggedOut,
            usage_limits: ShownLimits {
                models: false,
                ..Default::default()
            },
        };
        let entry = UsageProfileEntry::from(told);
        assert_eq!(entry.agent_key, Agent::Claude.key());
        assert_eq!(entry.home.as_deref(), Some("/p/w"));
        assert!(!entry.usage_limits.models);
        assert!(entry.logged_out && entry.default);
        let unknown = UsageProfileEntry::from(UsageProfile {
            standing: LoginStanding::Unknown,
            ..UsageProfile {
                id: "c".parse().unwrap(),
                name: "c".into(),
                default: false,
                account: Account {
                    agent: Agent::Codex,
                    home: None,
                },
                poll_usage: true,
                standing: LoginStanding::Unknown,
                usage_limits: Default::default(),
            }
        });
        assert!(!unknown.logged_out);
    }
}
