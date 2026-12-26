//! The limits on what sessions use of the work machine, and the gate command
//! of each repository.

use std::path::Path;

use serde::{Deserialize, Serialize};
use tsumugi_model::Agent;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::usage::GuardAction;

/// How the builds of a repository's worktrees share what they build.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum BuildCache {
    /// Each worktree builds into its own `target/`, as it would by hand.
    #[default]
    Own,
    /// Every worktree of a repository builds into one folder Tsumugi keeps,
    /// `CARGO_TARGET_DIR`, where cargo's own lock lets one build run at a
    /// time.
    Shared,
    /// Each worktree builds into its own `target/` and `sccache` is the
    /// compiler wrapper (`RUSTC_WRAPPER`), so what one built is not built
    /// again.
    Sccache,
}

/// Reserves shared by the profiles of one agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUsageGuard {
    /// The agent whose profiles use these reserves.
    pub agent: Agent,
    /// Session percentage to keep. Omit to inherit the shared value or set to 0 to ignore this limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_min_left_pct: Option<u8>,
    /// Week percentage to keep. Omit to inherit the shared value or set to 0 to ignore this limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_min_left_pct: Option<u8>,
}

/// The guard that holds what the queue starts, and what a session opens,
/// while the account it would run on has little of its usage limit left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UsageGuardSettings {
    /// Whether starts are held at all. An account whose usage is not known is
    /// never held.
    pub enabled: bool,
    /// The percentage of the Session limit to keep: a start is held while less
    /// is left. `0` leaves the Session limit out.
    pub session_min_left_pct: u8,
    /// The percentage of the Week limit to keep: a start is held while less is
    /// left. `0` leaves the Week limit out.
    pub week_min_left_pct: u8,
    /// What becomes of a start that is held: `ask` you, start it from the
    /// `fallback` profile, or `pause` it until the limit resets.
    pub action: GuardAction,
    /// The profile offered in place of one whose account runs low, by id. It is
    /// used only when it is another account with enough left itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_profile: Option<ProfileId>,
    /// Profiles tried in order after fallback_profile, using their defaults.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallback_profiles: Vec<ProfileId>,
    /// Per-agent reserves. The last entry for an agent wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentUsageGuard>,
}

impl Default for UsageGuardSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            session_min_left_pct: 20,
            week_min_left_pct: 10,
            action: GuardAction::default(),
            fallback_profile: None,
            fallback_profiles: Vec::new(),
            agents: Vec::new(),
        }
    }
}

impl UsageGuardSettings {
    pub fn candidates(&self) -> impl Iterator<Item = &ProfileId> {
        self.fallback_profile.iter().chain(&self.fallback_profiles)
    }
    pub fn set_candidates(&mut self, profiles: Vec<ProfileId>) {
        let mut profiles = profiles.into_iter();
        self.fallback_profile = profiles.next();
        self.fallback_profiles = profiles.collect();
    }

    pub fn agent_override(&self, agent: Agent) -> Option<&AgentUsageGuard> {
        self.agents.iter().rfind(|entry| entry.agent == agent)
    }

    pub fn session_min_left_pct_for(&self, agent: Agent) -> u8 {
        self.agent_override(agent)
            .and_then(|entry| entry.session_min_left_pct)
            .unwrap_or(self.session_min_left_pct)
    }

    pub fn week_min_left_pct_for(&self, agent: Agent) -> u8 {
        self.agent_override(agent)
            .and_then(|entry| entry.week_min_left_pct)
            .unwrap_or(self.week_min_left_pct)
    }

    pub fn set_agent_override(&mut self, agent: Agent, session: Option<u8>, week: Option<u8>) {
        self.agents.retain(|entry| entry.agent != agent);
        if session.is_some() || week.is_some() {
            self.agents.push(AgentUsageGuard {
                agent,
                session_min_left_pct: session.map(|n| n.min(100)),
                week_min_left_pct: week.map(|n| n.min(100)),
            });
        }
    }

    pub(crate) fn normalise(&mut self) {
        self.session_min_left_pct = self.session_min_left_pct.min(100);
        self.week_min_left_pct = self.week_min_left_pct.min(100);
        for entry in std::mem::take(&mut self.agents) {
            self.set_agent_override(
                entry.agent,
                entry.session_min_left_pct,
                entry.week_min_left_pct,
            );
        }
    }
}

/// What sessions may use of the work machine. Every limit is off at `0`, so
/// nothing changes until you set one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GovernorSettings {
    /// The most agent sessions that run at once on the work machine. A session
    /// another opens waits for room, and is refused, with how many run, once
    /// it has waited too long; sessions you open yourself are never held.
    pub max_sessions: u32,
    /// How many seconds a session another opens waits for room under
    /// `max_sessions` before it is refused.
    pub wait_seconds: u32,
    /// How many jobs the builds of the sessions Tsumugi starts run at once
    /// (`CARGO_BUILD_JOBS`).
    pub build_jobs: u32,
    /// How the builds of a repository's worktrees share their work: `own`, `shared` or `sccache`.
    pub build_cache: BuildCache,
    /// The size, in GiB, of a repository's worktrees above which Tsumugi warns.
    pub worktree_warn_gib: u32,
    /// Whether cleaning up a worktree also deletes its branch, which it does
    /// only for a branch the base already holds.
    pub cleanup_branches: bool,
    /// The usage each account keeps from what Tsumugi starts for you.
    pub usage_guard: UsageGuardSettings,
}

impl Default for GovernorSettings {
    fn default() -> Self {
        Self {
            max_sessions: 0,
            wait_seconds: 120,
            build_jobs: 0,
            build_cache: BuildCache::default(),
            worktree_warn_gib: 0,
            cleanup_branches: false,
            usage_guard: UsageGuardSettings::default(),
        }
    }
}

/// The command that is the gate of one repository, and the failures it is
/// known to have.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RepositoryGate {
    /// The repository's primary checkout, the directory holding its `.git`.
    pub path: String,
    /// The command line that runs the gate, for example `just ci`.
    pub command: String,
    /// Failures the gate always has on this machine: a failed test whose line
    /// holds one of these words does not fail the gate.
    pub known_failures: Vec<String>,
}

/// The gate of each repository: a repository is checked only by a command the
/// user wrote, never one the repository lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GateSettings {
    /// The repositories with a gate, each `[[gate.repositories]]` table one.
    pub repositories: Vec<RepositoryGate>,
}

impl GateSettings {
    /// The gate of the repository whose primary checkout is `primary`.
    pub fn of(&self, primary: &Path) -> Option<&RepositoryGate> {
        self.repositories
            .iter()
            .find(|gate| Path::new(&gate.path) == primary && !gate.command.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn nothing_is_limited_until_the_user_says_so() {
        let settings = Settings::parse("").unwrap();
        assert_eq!(settings.governor, GovernorSettings::default());
        assert_eq!(settings.governor.max_sessions, 0);
        assert_eq!(settings.governor.wait_seconds, 120);
        assert_eq!(settings.governor.build_cache, BuildCache::Own);
        assert!(settings.gate.repositories.is_empty());
    }

    #[test]
    fn the_limits_and_the_gates_are_read_and_written_back() {
        let text = "[governor]\nmax_sessions = 3\nwait_seconds = 30\nbuild_jobs = 4\nbuild_cache = 'shared'\n\
                    worktree_warn_gib = 50\ncleanup_branches = true\n\
                    [[gate.repositories]]\npath = '/r/api'\ncommand = 'just ci'\n\
                    known_failures = ['flaky_dns']\n";
        let settings = Settings::parse(text).unwrap();
        assert_eq!(settings.governor.max_sessions, 3);
        assert_eq!(settings.governor.wait_seconds, 30);
        assert_eq!(settings.governor.build_cache, BuildCache::Shared);
        assert!(settings.governor.cleanup_branches);
        let gate = settings.gate.of("/r/api".as_ref()).unwrap();
        assert_eq!(gate.command, "just ci");
        assert_eq!(gate.known_failures, ["flaky_dns"]);
        assert_eq!(
            Settings::parse(&toml::to_string_pretty(&settings).unwrap()).unwrap(),
            settings
        );
    }

    #[test]
    fn the_guard_is_on_and_asks_until_the_user_says_otherwise() {
        let guard = Settings::parse("[governor]\nmax_sessions = 1\n")
            .unwrap()
            .governor
            .usage_guard;
        assert!(guard.enabled);
        assert_eq!(guard.session_min_left_pct, 20);
        assert_eq!(guard.week_min_left_pct, 10);
        assert_eq!(guard.action, GuardAction::Ask);
        assert_eq!(guard.fallback_profile, None);
    }

    #[test]
    fn the_guards_settings_are_read_and_written_back() {
        for action in GuardAction::ALL {
            let text = format!(
                "[governor.usage_guard]\nenabled = false\nsession_min_left_pct = 35\n\
                 week_min_left_pct = 0\naction = '{}'\nfallback_profile = 'codex'\n",
                action.word()
            );
            let settings = Settings::parse(&text).unwrap();
            assert_eq!(
                settings.governor.usage_guard,
                UsageGuardSettings {
                    enabled: false,
                    session_min_left_pct: 35,
                    week_min_left_pct: 0,
                    action,
                    fallback_profile: Some("codex".parse().unwrap()),
                    fallback_profiles: Vec::new(),
                    agents: Vec::new(),
                }
            );
            assert_eq!(
                Settings::parse(&toml::to_string_pretty(&settings).unwrap()).unwrap(),
                settings
            );
            assert_eq!(GuardAction::parse(action.word()), Some(action));
        }
        let over = Settings::parse("[governor.usage_guard]\nsession_min_left_pct = 200\n").unwrap();
        assert_eq!(over.governor.usage_guard.session_min_left_pct, 100);
        assert!(Settings::parse("[governor.usage_guard]\naction = 'guess'\n").is_err());
        assert!(Settings::parse("[governor.usage_guard]\nweek_min_left_pct = -1\n").is_err());
    }

    #[test]
    fn a_repository_without_a_command_has_no_gate() {
        let settings =
            Settings::parse("[[gate.repositories]]\npath = '/r/api'\ncommand = '  '\n").unwrap();
        assert!(settings.gate.of("/r/api".as_ref()).is_none());
        assert!(settings.gate.of("/r/web".as_ref()).is_none());
    }

    #[test]
    fn what_is_not_a_setting_or_not_a_kind_of_cache_is_refused() {
        assert!(Settings::parse("[governor]\nmax_sessions = -1\n").is_err());
        assert!(Settings::parse("[governor]\nbuild_cache = 'nfs'\n").is_err());
        assert!(Settings::parse("[governor]\ncpu = 1\n").is_err());
        assert!(Settings::parse("[gate]\ncommand = 'just ci'\n").is_err());
    }
}
