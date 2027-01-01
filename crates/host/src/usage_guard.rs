//! The guard that holds what the queue starts, and what a session opens,
//! while the account it would run on has little of its usage limit left.
//!
//! [`judge`] decides over what [`Readings`] knows of each account; a start it
//! holds is kept in the store, asked about as a question of its own, and goes
//! on once the user lets it or its account has enough left again.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tsumugi_core::settings::{GuardAction, Settings, UsageGuardSettings};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::usage::{Limit, Window};
use tsumugi_model::{Agent, LocalIssue, TryAs};
use tsumugi_protocol::{
    Account, ChoiceOption, ChoiceQuestion, HeldStart, QuestionRead, QuestionReply, TreeChange,
    window_name,
};

use crate::delegation::store::{Store, history};
use crate::delegation::{Code, Error, Result};
use crate::watch::Watched;

/// How long a start waits for its account's usage to be read before it goes
/// on as one whose usage is not known.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long a session's request to start others waits for the readings. It is
/// shorter than what the queue waits, as the session can do nothing else
/// until it is answered.
pub(crate) const REQUEST_PATIENCE: Duration = Duration::from_secs(10);

/// How long a reading is judged by: until the watcher has read it again.
pub(crate) const CURRENT: Duration =
    Duration::from_secs(tsumugi_agents::usage::USAGE_TTL.as_secs() + PATIENCE.as_secs() * 2);

/// What is known of an account's limits.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reading {
    Known(Vec<Limit>),
    Reserved(Vec<Limit>, f64, usize, Option<String>),
    /// They are being read.
    Unread,
    /// They cannot be read, or the account has none.
    Unknown,
    /// Nor is the agent's program found, said of an automatic candidate.
    Missing,
}

#[derive(Debug, Default)]
struct Entry {
    /// When a start last asked for it.
    wanted: Option<Instant>,
    /// Since when a start waits for it to be read.
    since: Option<Instant>,
    read: Option<(Instant, Option<Vec<Limit>>)>,
}

/// The limits of each account as the usage watcher last read them, and the
/// accounts starts wait to be judged by.
#[derive(Debug, Default)]
pub(crate) struct Readings {
    /// None until the usage watcher runs: without one nothing is read, and
    /// nothing is worth waiting for.
    accounts: Mutex<Option<BTreeMap<Account, Entry>>>,
    asked: tokio::sync::Notify,
}

impl Readings {
    fn with<T>(&self, f: impl FnOnce(&mut Option<BTreeMap<Account, Entry>>) -> T) -> T {
        f(&mut self.accounts.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The usage watcher runs, and reads what is asked for.
    pub(crate) fn begin(&self) {
        self.with(|accounts| {
            accounts.get_or_insert_default();
        });
    }

    /// What is known of `account` at `now`, asking for it to be read when it
    /// is not known or no longer current.
    fn of(&self, account: &Account, now: Instant) -> Reading {
        let reading = self.with(|accounts| {
            let Some(accounts) = accounts else {
                return Reading::Unknown;
            };
            let entry = accounts.entry(account.clone()).or_default();
            entry.wanted = Some(now);
            match &entry.read {
                Some((at, limits)) if now.saturating_duration_since(*at) < CURRENT => {
                    entry.since = None;
                    limits.clone().map_or(Reading::Unknown, Reading::Known)
                }
                _ => {
                    let since = *entry.since.get_or_insert(now);
                    if now.saturating_duration_since(since) < PATIENCE {
                        Reading::Unread
                    } else {
                        Reading::Unknown
                    }
                }
            }
        });
        if reading == Reading::Unread {
            self.asked.notify_one();
        }
        reading
    }

    /// The limits of `account` as last read, while they are current; asks for nothing.
    pub(crate) fn last(&self, account: &Account, now: Instant) -> Option<Vec<Limit>> {
        self.with(|accounts| {
            let (at, limits) = accounts.as_ref()?.get(account)?.read.as_ref()?;
            (now.saturating_duration_since(*at) < CURRENT)
                .then(|| limits.clone())
                .flatten()
        })
    }

    /// The accounts starts wait on, or did a moment ago, at `now`.
    pub(crate) fn wanted(&self, now: Instant) -> Vec<Account> {
        self.with(|accounts| {
            accounts
                .iter()
                .flatten()
                .filter(|(_, entry)| {
                    entry
                        .wanted
                        .is_some_and(|at| now.saturating_duration_since(at) < PATIENCE * 2)
                })
                .map(|(account, _)| account.clone())
                .collect()
        })
    }

    /// `account` was read at `now`; whether a start waited for it.
    pub(crate) fn settle(
        &self,
        account: &Account,
        now: Instant,
        limits: Option<Vec<Limit>>,
    ) -> bool {
        self.with(|accounts| {
            let entry = accounts
                .get_or_insert_default()
                .entry(account.clone())
                .or_default();
            entry.read = Some((now, limits));
            entry.since = None;
            entry.wanted.is_some()
        })
    }

    /// Until a start asks for an account that is not known.
    pub(crate) async fn asked(&self) {
        self.asked.notified().await;
    }
}

/// The limit a start is held for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shortage {
    pub profile: ProfileId,
    pub label: String,
    pub agent: Agent,
    /// The model the start asked for, whose limits it is judged again by;
    /// none for the profile's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub window: Window,
    #[serde(default)]
    pub reservation: Option<String>,
    /// Whether nothing is left, whatever is reserved, so that a start would
    /// stop at once.
    #[serde(default)]
    pub spent: bool,
    /// The whole percentage left, and the one to keep.
    pub left: u8,
    pub keep: u8,
    pub resets_ms: Option<u64>,
}

impl Shortage {
    /// As `Claude Work has 14% of its Session limit left, below the 20% to keep`.
    pub(crate) fn says(&self) -> String {
        if let Some(reason) = &self.reservation {
            return format!(
                "{} has {reason} = {}% effective Session limit left, below the {}% to keep",
                self.label, self.left, self.keep
            );
        }
        format!(
            "{} has {}% of its {} limit left, below the {}% to keep",
            self.label,
            self.left,
            window_name(&self.window),
            self.keep
        )
    }
}

/// A profile a start goes on from in place of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Alternative {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    pub profile: ProfileId,
    pub label: String,
    /// Offered because no configured fallback could be, and so never moved to
    /// without the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
}

impl Alternative {
    fn offered(&self, models: &tsumugi_model::ModelCatalog, default: &str) -> bool {
        let model = self.model.as_deref().unwrap_or(default);
        let model = (!model.is_empty()).then_some(model);
        models.check(&self.profile, model).is_ok()
            && models
                .check_effort(&self.profile, model, self.effort.as_deref())
                .is_ok()
    }
}

fn forecast(limits: &mut [Limit], (session, week): (f64, f64)) {
    for limit in limits {
        limit.percent += match limit.window {
            Window::Session => session,
            Window::Week => week,
            _ => 0.,
        };
    }
}

/// A start moved to another profile, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Moved {
    pub to: Alternative,
    pub from: Shortage,
}

impl Moved {
    /// The launch of `launch` from the other profile: a model and an effort
    /// belong to the profile they were chosen for.
    pub(crate) fn launch(&self) -> TryAs {
        TryAs {
            profile: Some(self.to.profile.to_string()),
            model: self.to.model.clone(),
            effort: self.to.effort.clone(),
        }
    }

    pub(crate) fn says(&self) -> String {
        format!(
            "Started from {} instead: {}",
            self.to.label,
            self.from.says()
        )
    }
}

/// How a held start stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stands", rename_all = "snake_case")]
pub(crate) enum Standing {
    /// It waits for the user's choice.
    Asking,
    /// It waits for the limit to reset.
    Paused,
    /// The user let it go, from another profile when `moved` says so.
    Cleared { moved: bool },
}

/// A start as the store keeps it while it is held.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Held {
    pub name: String,
    pub short: Shortage,
    #[serde(
        default,
        deserialize_with = "read_choices",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub alternative: Vec<Alternative>,
    pub standing: Standing,
    /// What the session asked for, to be started once let go; none for an
    /// issue, which the queue holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Box<crate::delegation::protocol::Start>>,
}

fn read_choices<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Alternative>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        One(Alternative),
        Many(Vec<Alternative>),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::One(a) => vec![a],
        Stored::Many(v) => v,
    })
}

/// One thing the user may choose for a held start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Move(usize),
    Go,
    Wait,
}

impl Held {
    fn choices(&self) -> Vec<Choice> {
        let mut choices: Vec<_> = (0..self.alternative.len().min(253))
            .map(Choice::Move)
            .collect();
        choices.push(Choice::Go);
        if self.standing != Standing::Paused {
            choices.push(Choice::Wait);
            // The first of the two is the one pressed without reading.
            if self.short.spent {
                let last = choices.len();
                choices.swap(last - 2, last - 1);
            }
        }
        choices
    }

    /// The start with the choice numbered `number`, from 1, made.
    fn chosen(&mut self, number: u8) -> Option<Standing> {
        let at = usize::from(number).checked_sub(1)?;
        Some(match self.choices().get(at)? {
            Choice::Move(i) => {
                self.alternative.swap(0, *i);
                Standing::Cleared { moved: true }
            }
            Choice::Go => Standing::Cleared { moved: false },
            Choice::Wait => Standing::Paused,
        })
    }

    /// Where a start let go goes on; none while it is still held.
    pub(crate) fn cleared(&self) -> Option<Option<Moved>> {
        let Standing::Cleared { moved } = self.standing else {
            return None;
        };
        Some(
            self.alternative
                .first()
                .cloned()
                .filter(|_| moved)
                .map(|to| Moved {
                    to,
                    from: self.short.clone(),
                }),
        )
    }

    fn question(&self) -> ChoiceQuestion {
        let option = |label: String, about: &str| ChoiceOption {
            label,
            about: about.into(),
        };
        ChoiceQuestion {
            header: "Usage".into(),
            text: format!("“{}” is held: {}.", self.name, self.short.says()),
            options: self
                .choices()
                .into_iter()
                .map(|choice| match choice {
                    Choice::Move(i) => {
                        let to = &self.alternative[i];
                        option(
                            format!("Start it from {}", to.label),
                            format!(
                                "{} {}",
                                to.model.as_deref().unwrap_or("Profile default"),
                                to.effort.as_deref().unwrap_or("")
                            )
                            .trim_end(),
                        )
                    }
                    Choice::Go => option(
                        "Start it as it is".into(),
                        if self.short.spent {
                            "Nothing is left: it would stop at once."
                        } else {
                            "This once; the next start is judged again."
                        },
                    ),
                    Choice::Wait => option(
                        "Wait until the limit resets".into(),
                        "It then starts by itself.",
                    ),
                })
                .collect(),
            multiple: false,
            allows_own: false,
        }
    }
}

/// `settings` as work nobody waits for is judged by: by what the guard keeps,
/// and, whether or not it is on, never on an account with nothing left, where
/// the work would stop at once.
pub(crate) fn unattended(settings: &Settings) -> Settings {
    let mut settings = settings.clone();
    let guard = &mut settings.governor.usage_guard;
    if !guard.enabled {
        guard.enabled = true;
        guard.session_min_left_pct = 0;
        guard.week_min_left_pct = 0;
        guard.agents.clear();
    }
    // Keeping the last percent holds a spent account and no other.
    guard.session_min_left_pct = guard.session_min_left_pct.max(1);
    guard.week_min_left_pct = guard.week_min_left_pct.max(1);
    for entry in &mut guard.agents {
        entry.session_min_left_pct = entry.session_min_left_pct.map(|keep| keep.max(1));
        entry.week_min_left_pct = entry.week_min_left_pct.map(|keep| keep.max(1));
    }
    settings
}

/// What becomes of a start.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Verdict {
    Go,
    /// Its account is being read; judge it again.
    Unread,
    Move(Moved),
    Hold {
        short: Shortage,
        alternative: Vec<Alternative>,
        standing: Standing,
    },
}

/// Of the limits `guard` keeps some of, those a start with `model` draws on,
/// the one that is short at `now_ms`; with both short, the one that resets
/// later, as the start waits for it.
#[allow(clippy::too_many_arguments)]
fn shortage(
    guard: &UsageGuardSettings,
    profile: &AgentProfile,
    model: Option<&str>,
    limits: &[Limit],
    reserved: f64,
    running: usize,
    typical: Option<&str>,
    now_ms: u64,
) -> Option<Shortage> {
    let (session, week) = tsumugi_agents::adapter(profile.agent())
        .usage_windows(model.unwrap_or_else(|| profile.options.model()));
    limits
        .iter()
        .filter(|limit| limit.resets_ms.is_none_or(|at| at > now_ms))
        .filter_map(|limit| {
            let keep = if limit.window == session {
                guard.session_min_left_pct_for(profile.agent())
            } else if limit.window == week {
                guard.week_min_left_pct_for(profile.agent())
            } else {
                0
            };
            let left = (100.0 - limit.percent).clamp(0.0, 100.0);
            let reservation = (limit.window == Window::Session && reserved > 0.).then(|| {
                format!(
                    "{}{left:.1}% - {reserved:.1}% reserved for {running} running",
                    typical.unwrap_or_default()
                )
            });
            let spent = left < 1.0;
            let left = if reservation.is_some() {
                crate::delegation::store::history::effective_left(left, reserved)
            } else {
                left
            };
            (keep > 0 && left < f64::from(keep)).then(|| Shortage {
                reservation,
                spent,
                profile: profile.id.clone(),
                label: profile.label().to_owned(),
                agent: profile.agent(),
                model: model.map(str::to_owned),
                window: limit.window.clone(),
                // Rounded down, so what is below the threshold reads so.
                left: left as u8,
                keep,
                resets_ms: limit.resets_ms,
            })
        })
        .max_by_key(|short| short.resets_ms.unwrap_or(u64::MAX))
}

fn account(profile: &AgentProfile) -> Account {
    Account {
        agent: profile.agent(),
        home: profile.home.clone(),
    }
}

/// How short a start as `to` from `other` would be by `reading` of its
/// account; none while that is being read or where it cannot start.
fn lacks(
    guard: &UsageGuardSettings,
    other: &AgentProfile,
    to: &Alternative,
    reading: Reading,
    now_ms: u64,
) -> Option<Option<Shortage>> {
    let (limits, reserved, running) = match reading {
        Reading::Known(limits) => (limits, 0., 0),
        Reading::Reserved(limits, reserved, running, _) => (limits, reserved, running),
        Reading::Unknown => return Some(None),
        Reading::Unread | Reading::Missing => return None,
    };
    Some(shortage(
        guard,
        other,
        to.model.as_deref(),
        &limits,
        reserved,
        running,
        None,
        now_ms,
    ))
}

/// The least left, in percent, of the limits a start from `profile` draws on;
/// none when none of them is known.
fn room(profile: &AgentProfile, reading: &Reading, now_ms: u64) -> Option<f64> {
    let (limits, reserved) = match reading {
        Reading::Known(limits) => (limits, 0.),
        Reading::Reserved(limits, reserved, ..) => (limits, *reserved),
        Reading::Unread | Reading::Unknown | Reading::Missing => return None,
    };
    let (session, week) =
        tsumugi_agents::adapter(profile.agent()).usage_windows(profile.options.model());
    limits
        .iter()
        .filter(|limit| limit.window == session || limit.window == week)
        .map(|limit| {
            let left = if limit.resets_ms.is_some_and(|at| at <= now_ms) {
                100.0
            } else {
                (100.0 - limit.percent).clamp(0.0, 100.0)
            };
            if limit.window == Window::Session && reserved > 0. {
                crate::delegation::store::history::effective_left(left, reserved)
            } else {
                left
            }
        })
        .min_by(f64::total_cmp)
}

/// What becomes of a start from the profile `id` with `model`, the profile's
/// own when none is named, by what `read` knows of each profile's account. The fallback has to be of another account, one
/// `runs` takes and one that is not short itself. A start held with no such
/// fallback is offered the other profiles that are all of these.
fn judge(
    settings: &Settings,
    (id, model): (&ProfileId, Option<&str>),
    tier: Option<&str>,
    runs: impl Fn(Agent) -> bool,
    mut read: impl FnMut(&AgentProfile, Option<&Alternative>) -> Reading,
    now_ms: u64,
) -> Verdict {
    let guard = &settings.governor.usage_guard;
    let Some(profile) = settings.find_profile(id).filter(|_| guard.enabled) else {
        return Verdict::Go;
    };
    let profile = profile.as_ref();
    let model = model.filter(|model| !model.is_empty());
    let (limits, reserved, running, typical) = match read(profile, None) {
        Reading::Reserved(l, p, n, t) => (l, p, n, t),
        Reading::Known(limits) => (limits, 0., 0, None),
        Reading::Unread => return Verdict::Unread,
        Reading::Unknown | Reading::Missing => return Verdict::Go,
    };
    let Some(short) = shortage(
        guard,
        profile,
        model,
        &limits,
        reserved,
        running,
        typical.as_deref(),
        now_ms,
    ) else {
        return Verdict::Go;
    };
    let mut short = short;
    let mut alternative = Vec::new();
    let mut seen = BTreeSet::new();
    let tiers = tier
        .and_then(|t| settings.presets.iter().find(|p| p.name == t))
        .into_iter()
        .flat_map(|t| &t.fallbacks)
        .map(|f| (&f.profile, f.model.as_str(), f.effort.as_str()));
    let mut earliest = short.resets_ms;
    let candidate = |other: &AgentProfile, model: &str, effort: &str, automatic: bool| {
        if account(other) == account(profile) || !runs(other.agent()) {
            return None;
        }
        let to = Alternative {
            profile: other.id.clone(),
            label: other.label().to_owned(),
            model: (!model.is_empty()).then(|| model.to_owned()),
            effort: (!effort.is_empty()).then(|| effort.to_owned()),
            automatic,
        };
        to.offered(
            &crate::environment::models()
                .lock()
                .expect("the models' lock"),
            other.options.model(),
        )
        .then_some(to)
    };
    for (id, model, effort) in tiers.chain(guard.candidates().map(|id| (id, "", ""))) {
        let Some(other) = settings.find_profile(id) else {
            continue;
        };
        let other = other.as_ref();
        if seen.contains(id) {
            continue;
        }
        let Some(to) = candidate(other, model, effort, false) else {
            continue;
        };
        seen.insert(id.clone());
        let Some(deficit) = lacks(guard, other, &to, read(other, Some(&to)), now_ms) else {
            return Verdict::Unread;
        };
        if let Some(low) = deficit {
            earliest = earliest.into_iter().chain(low.resets_ms).min();
        } else if guard.action == GuardAction::Fallback {
            return Verdict::Move(Moved { to, from: short });
        } else {
            alternative.push(to);
        }
    }
    if alternative.is_empty() {
        short.resets_ms = earliest;
        let mut others = Vec::new();
        for other in &settings.profiles {
            if seen.contains(&other.id) {
                continue;
            }
            let Some(to) = candidate(other, "", "", true) else {
                continue;
            };
            let reading = read(other, Some(&to));
            let left = room(other, &reading, now_ms);
            // One still being read is left out, not waited for.
            if lacks(guard, other, &to, reading, now_ms) == Some(None) {
                others.push((left, to));
            }
        }
        // Stable, so that equals keep the settings' order; unknown goes last.
        others.sort_by(|(a, _), (b, _)| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        alternative.extend(others.into_iter().map(|(_, to)| to));
    }
    let standing = if guard.action == GuardAction::Pause {
        Standing::Paused
    } else {
        Standing::Asking
    };
    Verdict::Hold {
        short,
        alternative,
        standing,
    }
}

#[derive(Default)]
struct Reports {
    accounts: HashMap<Account, Option<history::Report>>,
    #[cfg(test)]
    reads: Vec<std::thread::ThreadId>,
}

struct Inputs {
    settings: Settings,
    readings: Arc<Readings>,
    database: std::path::PathBuf,
}

/// All candidates in a pass see the same history, but each profile and
/// fallback still gets its own forecast.
pub(crate) struct Review {
    inputs: Arc<Inputs>,
    since: u64,
    reports: Reports,
}

impl Review {
    pub(crate) fn new(watched: &Watched, root: &Path, settings: &Settings) -> Self {
        Self {
            inputs: Arc::new(Inputs {
                settings: settings.clone(),
                readings: watched.usage_readings(),
                database: crate::delegation::app::database(root),
            }),
            since: history::since(14),
            reports: Reports::default(),
        }
    }

    pub(crate) async fn verdict(
        &mut self,
        (id, model): (&ProfileId, Option<&str>),
        tier: Option<&str>,
        runs: impl Fn(Agent) -> bool + Send + 'static,
    ) -> Verdict {
        let mut review = Self {
            inputs: self.inputs.clone(),
            since: self.since,
            reports: std::mem::take(&mut self.reports),
        };
        let (id, model) = (id.clone(), model.map(str::to_owned));
        let tier = tier.map(str::to_owned);
        let (reports, verdict) = crate::environment::spawn_blocking(move || {
            let verdict = review.evaluate((&id, model.as_deref()), tier.as_deref(), runs);
            (review.reports, verdict)
        })
        .await
        .expect("usage guard review");
        self.reports = reports;
        verdict
    }

    fn evaluate(
        &mut self,
        start: (&ProfileId, Option<&str>),
        tier: Option<&str>,
        runs: impl Fn(Agent) -> bool,
    ) -> Verdict {
        let now = Instant::now();
        judge(
            &self.inputs.settings,
            start,
            tier,
            runs,
            |profile, to| {
                let reading = self
                    .reports
                    .read(&self.inputs, self.since, now, profile, to);
                let automatic = to.is_some_and(|to| to.automatic);
                if automatic && matches!(reading, Reading::Unknown) && !installed(profile) {
                    return Reading::Missing;
                }
                reading
            },
            tsumugi_model::time::now_ms(),
        )
    }
}

/// Whether the program of `profile` is found without its shell's startup
/// files, which are not run to offer it.
fn installed(profile: &AgentProfile) -> bool {
    let launch = &profile.launch;
    let program = launch
        .command
        .first()
        .cloned()
        .unwrap_or_else(|| tsumugi_agents::adapter(profile.agent()).program());
    let env: Vec<_> = launch.env.clone().into_iter().collect();
    tsumugi_sys::path::runnable(&program, std::path::Path::new("/"), &env)
}

impl Reports {
    fn read(
        &mut self,
        inputs: &Inputs,
        since: u64,
        now: Instant,
        profile: &AgentProfile,
        to: Option<&Alternative>,
    ) -> Reading {
        let Inputs {
            settings,
            readings,
            database,
        } = inputs;
        let account = account(profile);
        if !tsumugi_agents::adapter(profile.agent())
            .capabilities()
            .usage_limits
            || !crate::watch::polled(&settings.profiles, &account)
        {
            return Reading::Unknown;
        }
        let reading = readings.of(&account, now);
        let Reading::Known(mut limits) = reading else {
            return reading;
        };
        let report = self.accounts.entry(account.clone()).or_insert_with(|| {
            Store::with_pooled(database.to_owned(), |db| {
                #[cfg(test)]
                self.reads.push(std::thread::current().id());
                db.usage_report(
                    &account,
                    since,
                    settings
                        .governor
                        .usage_guard
                        .session_min_left_pct_for(profile.agent()),
                )
            })
            .ok()
        });
        let Some(report) = report else {
            return Reading::Known(limits);
        };
        if let Some(to) = to {
            let mut context = tsumugi_agents::AgentContext::new(profile, "");
            if let Some(model) = &to.model {
                context.options.model_mut().clone_from(model);
            }
            if let Some(level) = &to.effort
                && let Some(field) = context.options.effort_mut()
            {
                field.clone_from(level);
            }
            let catalog = crate::environment::models()
                .lock()
                .expect("the models' lock")
                .view();
            let effort = crate::execution::launch_effort(&mut context, &catalog);
            let (session, week) = report.cost(
                profile.id.as_str(),
                context.options.model(),
                effort.as_deref(),
            );
            forecast(&mut limits, (session, week));
        }
        if report.reserved == 0. || report.session_left.is_none() {
            return Reading::Known(limits);
        }
        let typical = report.summary(profile).map(|e| {
            format!(
                "a typical cost of ~{:.1}% per {}{} run. Session quota: ",
                e.cost,
                e.model,
                e.effort.map(|v| format!(" {v}")).unwrap_or_default()
            )
        });
        Reading::Reserved(limits, report.reserved, report.reserving, typical)
    }
}

/// [`Review::verdict`], once the accounts it is by have been read, or
/// [`Verdict::Unread`] when they have not been by `until`.
pub(crate) async fn settled(
    watched: &Watched,
    root: &Path,
    settings: &Settings,
    start: (&ProfileId, Option<&str>),
    tier: Option<&str>,
    runs: fn(Agent) -> bool,
    until: Instant,
) -> Verdict {
    let mut review = Review::new(watched, root, settings);
    loop {
        match review.verdict(start, tier, runs).await {
            Verdict::Unread if Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                review.reports = Reports::default();
                review.since = history::since(14);
            }
            settled => return settled,
        }
    }
}

/// What to do with a held start judged again: `None` keeps it as it is.
pub(crate) fn again(held: &Held, verdict: &Verdict, now_ms: u64) -> Option<Verdict> {
    let waits_out = held.standing == Standing::Paused
        && held.short.resets_ms.is_none_or(|resets| resets > now_ms);
    match verdict {
        Verdict::Unread => None,
        Verdict::Go => Some(Verdict::Go),
        // One the user chose to wait with waits for the reset it was held for.
        Verdict::Move(_) | Verdict::Hold { .. } if waits_out => None,
        Verdict::Move(moved) => Some(Verdict::Move(moved.clone())),
        Verdict::Hold {
            standing,
            alternative,
            short,
        } => (held.standing == Standing::Paused
            || short.resets_ms != held.short.resets_ms
            || short.spent != held.short.spent
            || *standing != held.standing
            || !same_choices(alternative, &held.alternative))
        .then(|| verdict.clone()),
    }
}

/// Whether the two offer the same. Automatic candidates change order with
/// what is left of each, which is no reason to ask anew.
fn same_choices(new: &[Alternative], old: &[Alternative]) -> bool {
    new == old || new.len() == old.len() && new.iter().all(|to| to.automatic && old.contains(to))
}

/// Judge the issues the queue would start now: those that may, each from
/// another profile when it is moved. The others are kept held in the store.
pub(crate) async fn clear_queue(
    watched: &Watched,
    root: &Path,
    settings: &Settings,
) -> Result<HashMap<String, Option<Moved>>> {
    let (due, kept) = crate::delegation::app::with_store(root, |store| {
        store.forget_idle_held_issues()?;
        let due = store.due_local_issues()?;
        let mut launches = Vec::with_capacity(due.len());
        for issue in due {
            let bot = issue.bot.as_deref().map(|id| store.bot(id)).transpose();
            let launch = store.local_issue_launch(&issue.id)?;
            launches.push((issue, launch, bot));
        }
        Ok((launches, store.held_starts()?))
    })
    .await?;
    let mut cleared = HashMap::new();
    let mut changes = Vec::new();
    let now_ms = tsumugi_model::time::now_ms();
    let mut review = None;
    for (issue, launch, bot) in due {
        let held = kept
            .iter()
            .find(|row| row.issue.as_deref() == Some(&issue.id));
        if let Some(moved) = held.and_then(|row| row.held.cleared()) {
            cleared.insert(issue.id, moved);
            continue;
        }
        // One whose launch does not hold together goes on, to fail saying why.
        let profile = bot.ok().and_then(|bot| {
            let launch = crate::local_issues::led_as(launch, bot.as_ref());
            let named = crate::local_issues::profile_id(&launch).ok()?;
            crate::programs::starting(settings, None, named.as_ref())
                .ok()
                .map(|context| (context.profile, launch.model))
        });
        let read_only = issue.project.is_some();
        let verdict = if let Some((profile, model)) = profile {
            review
                .get_or_insert_with(|| Review::new(watched, root, settings))
                .verdict((&profile, model.as_deref()), None, move |agent| {
                    !(read_only && agent == Agent::Generic)
                })
                .await
        } else {
            Verdict::Go
        };
        let verdict = match held {
            Some(row) => match again(&row.held, &verdict, now_ms) {
                Some(verdict) => verdict,
                None => continue,
            },
            None => verdict,
        };
        match verdict {
            Verdict::Go => {
                cleared.insert(issue.id, None);
            }
            Verdict::Move(moved) => {
                cleared.insert(issue.id, Some(moved));
            }
            Verdict::Unread => {}
            Verdict::Hold {
                short,
                alternative,
                standing,
            } => changes.push((issue, short, alternative, standing)),
        }
    }
    if !changes.is_empty() {
        crate::delegation::app::with_store(root, move |store| {
            for (issue, short, alternative, standing) in changes {
                store.hold_issue(
                    &issue.id,
                    &Held {
                        name: name_of(&issue),
                        short,
                        alternative,
                        standing,
                        start: None,
                    },
                )?;
            }
            Ok(())
        })
        .await?;
    }
    Ok(cleared)
}

fn name_of(issue: &LocalIssue) -> String {
    match issue.tag() {
        Some(tag) => format!("{tag} {}", issue.title),
        None => issue.title.clone(),
    }
}

/// Tell the windows of the starts held now.
pub(crate) async fn publish(watched: &Watched, root: &Path) -> Result<()> {
    let starts =
        crate::delegation::app::with_store(root, |store: &mut Store| store.shown_held_starts())
            .await?;
    watched.record([TreeChange::HeldStarts { starts }]);
    Ok(())
}

/// A row of the store as clients are told of it; none once it was let go.
pub(crate) fn shown(
    key: u64,
    issue: Option<String>,
    opener: Option<String>,
    held: &Held,
) -> Option<HeldStart> {
    if held.cleared().is_some() {
        return None;
    }
    Some(HeldStart {
        id: HeldStart::id_of(&key.to_string()),
        name: held.name.clone(),
        issue,
        opener,
        profile: held.short.label.clone(),
        agent: held.short.agent,
        window: held.short.window.clone(),
        left: held.short.left,
        resets_ms: held.short.resets_ms,
        paused: held.standing == Standing::Paused,
        no_configured_fallbacks: held.alternative.iter().all(|to| to.automatic),
        question: QuestionRead {
            wait: key,
            questions: vec![held.question()],
            secrets: Vec::new(),
        },
    })
}

/// The user answered the held start `id` with `replies`.
pub(crate) async fn answer(
    watched: &Watched,
    root: &Path,
    id: &str,
    wait: u64,
    replies: &[QuestionReply],
) -> Result<()> {
    let gone = || {
        Error::new(
            Code::NotFound,
            "this start no longer waits for an answer; it was answered, went on or was withdrawn",
        )
    };
    if HeldStart::id_of(&wait.to_string()) != id {
        return Err(gone());
    }
    let [
        QuestionReply {
            picked, own: None, ..
        },
    ] = replies
    else {
        return Err(Error::new(Code::Invalid, "choose one option"));
    };
    let &[number] = picked.as_slice() else {
        return Err(Error::new(Code::Invalid, "choose one option"));
    };
    crate::delegation::app::with_store(root, move |store| {
        let mut row = store
            .held_starts()?
            .into_iter()
            .find(|row| row.key == wait && row.held.cleared().is_none())
            .ok_or_else(gone)?;
        row.held.standing = row
            .held
            .chosen(number)
            .ok_or_else(|| Error::new(Code::Invalid, "the question has no such option"))?;
        // Waiting is asked about under a new key, so an answer to the question
        // as it was does not reach the one that takes its place.
        store.replace_held_start(wait, &row.held)
    })
    .await?;
    publish(watched, root).await?;
    watched.relist();
    Ok(())
}

/// Record on the timeline of the session `code` that it was moved, and tell
/// the windows.
pub(crate) async fn record_move(
    watched: &Watched,
    root: &Path,
    name: &str,
    code: tsumugi_model::SessionCode,
    moved: &Moved,
) {
    use tsumugi_model::timeline::{Entry, Op, Status};
    let text = moved.says();
    let entry = Entry {
        order: None,
        at_ms: tsumugi_model::time::now_ms(),
        ops: vec![Op::Add {
            id: tsumugi_model::timeline::mirror::MOVED.into(),
            parent: None,
            title: text.clone(),
            weight: Some(0.0),
            status: Some(Status::Completed),
            progress: None,
            description: None,
            note: None,
        }],
    };
    if let Err(error) =
        crate::delegation::app::with_store(root, move |store| store.record_timeline(&code, &entry))
            .await
    {
        tracing::warn!(%error, "cannot record why a session was started from another profile");
    }
    tell(watched, format!("{name}: {text}"));
}

fn tell(watched: &Watched, text: String) {
    let windows = watched.host().windows();
    for window in windows {
        watched.tell(
            window,
            tsumugi_protocol::Event::Told(tsumugi_protocol::Told::Notice { text: text.clone() }),
        );
    }
}

/// The issues among `cleared` that may be claimed.
pub(crate) fn claimable(cleared: &HashMap<String, Option<Moved>>) -> BTreeSet<String> {
    cleared.keys().cloned().collect()
}

#[cfg(test)]
mod tests;
