//! Curated work-machine settings for the Android app: read and patched by
//! changed fields without transmitting raw `settings.toml`, environment
//! variables, raw launch commands, login paths, or desktop-only preferences.

use serde::{Deserialize, Serialize};
use tsumugi_model::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, OpenCodeOptions, PiOptions,
    SessionOptions,
};
use tsumugi_model::profile::{AgentOptions, ProfileId};
use tsumugi_model::usage::{GuardAction, ShownLimits};
use tsumugi_model::{Agent, Set};

/// Snapshot of the work-machine settings safe to share with Android, paired
/// with an opaque revision fingerprint for conflict-checked saving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSettingsSnapshot {
    /// Opaque fingerprint of `settings.toml` (`missing`, `sha256:...`, or `unreadable:...`).
    pub revision: String,
    /// Present when `settings.toml` is invalid or unreadable on the work machine;
    /// saving is refused until fixed there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
    pub settings: MobileMachineSettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_models: Vec<MobileProfileModels>,
}

/// Discovered models for one startable profile, without exposing its login folder path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileProfileModels {
    pub profile: ProfileId,
    pub label: String,
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<MobileModelChoice>,
    /// The efforts the profile's agent takes for a model the provider did not
    /// list or while it has not answered. A host before
    /// [`crate::MOBILE_EFFORT`] sends none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileModelChoice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The efforts the model takes; empty when it takes none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileMachineSettings {
    pub suggestions: MobileSuggestionsSettings,
    pub default_profile: ProfileId,
    pub profiles: Vec<MobileAgentProfile>,
    pub leader: MobileLeaderSettings,
    pub general: MobileGeneralSettings,
    pub programs: MobileProgramsSettings,
    /// None from a host before [`crate::HELD_STARTS`], which has no guard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_guard: Option<MobileUsageGuardSettings>,
    /// None from a host before [`crate::VOICE_INPUT`], which corrects no
    /// dictation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_input: Option<MobileVoiceInputSettings>,
    /// None from a host before [`crate::LESSONS`], which looks for no
    /// lessons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lessons: Option<MobileLessonsSettings>,
}

/// Whether the work host looks for lesson candidates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileLessonsSettings {
    pub enabled: bool,
}

/// The model that corrects what the phone heard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileVoiceInputSettings {
    /// None while the work host chooses by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refiner: Option<MobileModelTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileAgentUsageGuard {
    pub agent: Agent,
    pub session_min_left_pct: Option<u8>,
    pub week_min_left_pct: Option<u8>,
}

/// The guard that holds starts while their account has little usage left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileUsageGuardSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<MobileAgentUsageGuard>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_profiles: Option<Vec<ProfileId>>,
    pub enabled: bool,
    pub session_min_left_pct: u8,
    pub week_min_left_pct: u8,
    pub action: GuardAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_profile: Option<ProfileId>,
}

/// A profile and model pair used for prompt suggestions, correcting dictation,
/// the leader, and worker tiers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileModelTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileId>,
    #[serde(default)]
    pub model: String,
    /// The reasoning effort a worker tier runs at; empty for the profile's
    /// own. The suggestions generator keeps none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSuggestionsSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<MobileModelTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileAgentProfile {
    pub id: ProfileId,
    pub name: String,
    pub agent: Agent,
    /// True when the profile keeps a login folder of its own; false for the terminal's login.
    pub own_login: bool,
    pub poll_usage: bool,
    /// Whether this profile's agent reports account usage limits.
    pub reports_usage: bool,
    pub usage_limits: ShownLimits,
    pub options: MobileAgentOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
/// Tagged apart from its content: OpenCode's options carry a field of their
/// own named `agent`, which an internal tag would collide with.
#[serde(tag = "agent", content = "options", rename_all = "snake_case")]
pub enum MobileAgentOptions {
    Claude(SessionOptions),
    Codex(CodexOptions),
    Pi(PiOptions),
    OpenCode(OpenCodeOptions),
    Cursor(CursorOptions),
    Antigravity(AntigravityOptions),
    Generic(GenericOptions),
}

impl MobileAgentOptions {
    pub fn agent(&self) -> Agent {
        match self {
            Self::Claude(_) => Agent::Claude,
            Self::Codex(_) => Agent::Codex,
            Self::Pi(_) => Agent::Pi,
            Self::OpenCode(_) => Agent::OpenCode,
            Self::Cursor(_) => Agent::Cursor,
            Self::Antigravity(_) => Agent::Antigravity,
            Self::Generic(_) => Agent::Generic,
        }
    }
}

impl From<&AgentOptions> for MobileAgentOptions {
    fn from(options: &AgentOptions) -> Self {
        match options {
            AgentOptions::Claude(o) => Self::Claude(o.clone()),
            AgentOptions::Codex(o) => Self::Codex(o.clone()),
            AgentOptions::Pi(o) => Self::Pi(o.clone()),
            AgentOptions::OpenCode(o) => Self::OpenCode(o.clone()),
            AgentOptions::Cursor(o) => Self::Cursor(o.clone()),
            AgentOptions::Antigravity(o) => Self::Antigravity(o.clone()),
            AgentOptions::Generic(o) => Self::Generic(o.clone()),
        }
    }
}

impl From<MobileAgentOptions> for AgentOptions {
    fn from(options: MobileAgentOptions) -> Self {
        match options {
            MobileAgentOptions::Claude(o) => Self::Claude(o),
            MobileAgentOptions::Codex(o) => Self::Codex(o),
            MobileAgentOptions::Pi(o) => Self::Pi(o),
            MobileAgentOptions::OpenCode(o) => Self::OpenCode(o),
            MobileAgentOptions::Cursor(o) => Self::Cursor(o),
            MobileAgentOptions::Antigravity(o) => Self::Antigravity(o),
            MobileAgentOptions::Generic(o) => Self::Generic(o),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileLeaderSettings {
    pub language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileId>,
    pub model: String,
    pub max_workers: u32,
    pub ask_opener: bool,
    pub tiers: MobileWorkerTiers,
    pub discretion: MobileDiscretionSettings,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileWorkerTiers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_fallbacks: Option<Vec<MobileModelTarget>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_fallbacks: Option<Vec<MobileModelTarget>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy_fallbacks: Option<Vec<MobileModelTarget>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<MobileModelTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<MobileModelTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy: Option<MobileModelTarget>,
}

/// Each flag is true when the leader decides itself (`decide`) and false when it asks first (`ask`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileDiscretionSettings {
    pub manage_sessions: bool,
    pub merge_to_main: bool,
    pub merge_over_changes: bool,
    pub remove_worktrees: bool,
    pub close_issues: bool,
    pub push: bool,
    pub force: bool,
    pub delete_unmerged_branches: bool,
    pub research_issues: bool,
    pub design_choices: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileGeneralSettings {
    pub keep_awake: bool,
    pub close_successful_commands: bool,
    pub scratch_dir: String,
    pub rename_sessions: bool,
    pub picker_ghq: bool,
    pub picker_roots: Vec<String>,
    pub log_commits: u32,
    pub diff_lines: u32,
    pub links_shown: u32,
    pub links_kept: u32,
}

/// Summary of shell and Neovim launch configuration without exposing raw
/// commands or environment variables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileProgramsSettings {
    pub shell_custom_command: bool,
    pub shell_env_count: u32,
    pub neovim_custom_command: bool,
    pub neovim_via_shell: bool,
    pub neovim_env_count: u32,
}

/// Partial update to work-machine settings. Only present fields are applied;
/// omitted and unexposed settings remain untouched.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<MobileSuggestionsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<MobileAgentProfilePatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<MobileLeaderPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub general: Option<MobileGeneralPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<MobileProgramsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_guard: Option<MobileUsageGuardPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_input: Option<MobileVoiceInputPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lessons: Option<MobileLessonsPatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileLessonsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileVoiceInputPatch {
    #[serde(default, skip_serializing_if = "is_keep")]
    pub refiner: Set<MobileModelTarget>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileUsageGuardPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<MobileAgentUsageGuard>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_profiles: Option<Vec<ProfileId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_min_left_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_min_left_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<GuardAction>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub fallback_profile: Set<ProfileId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSuggestionsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub generator: Set<MobileModelTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileAgentProfilePatch {
    pub id: ProfileId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_usage: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_limits: Option<ShownLimits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MobileAgentOptions>,
    /// A Claude profile's effort, empty clearing it. None leaves the host's
    /// own, as a phone before [`crate::MOBILE_EFFORT`] always does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileLeaderPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_fallbacks: Option<Vec<MobileModelTarget>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_fallbacks: Option<Vec<MobileModelTarget>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy_fallbacks: Option<Vec<MobileModelTarget>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub profile: Set<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_opener: Option<bool>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub light: Set<MobileModelTarget>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub standard: Set<MobileModelTarget>,
    #[serde(default, skip_serializing_if = "is_keep")]
    pub heavy: Set<MobileModelTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discretion: Option<MobileDiscretionPatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileDiscretionPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manage_sessions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_to_main: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_over_changes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_worktrees: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_issues: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_unmerged_branches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_issues: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_choices: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileGeneralPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_successful_commands: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename_sessions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker_ghq: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker_roots: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_commits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_lines: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links_shown: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links_kept: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileProgramsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neovim_via_shell: Option<bool>,
}

fn is_keep<T>(set: &Set<T>) -> bool {
    matches!(set, Set::Keep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Ask};

    #[test]
    fn every_agent_s_options_cross_the_wire_including_opencode_s_own_agent() {
        let opencode = MobileAgentOptions::OpenCode(OpenCodeOptions {
            agent: "build".into(),
            ..OpenCodeOptions::default()
        });
        for options in [
            MobileAgentOptions::Claude(SessionOptions::default()),
            MobileAgentOptions::Codex(CodexOptions::default()),
            opencode,
        ] {
            let line = serde_json::to_string(&options).unwrap();
            let back: MobileAgentOptions = serde_json::from_str(&line).unwrap();
            assert_eq!(back, options, "{line}");
        }
    }

    fn sample_snapshot() -> MobileSettingsSnapshot {
        MobileSettingsSnapshot {
            revision: "sha256:abc".into(),
            settings_error: None,
            settings: MobileMachineSettings {
                suggestions: MobileSuggestionsSettings {
                    enabled: true,
                    generator: Some(MobileModelTarget {
                        profile: Some("claude".parse().unwrap()),
                        model: "haiku".into(),
                        effort: String::new(),
                    }),
                },
                default_profile: "claude".parse().unwrap(),
                profiles: vec![MobileAgentProfile {
                    id: "claude".parse().unwrap(),
                    name: "Claude".into(),
                    agent: Agent::Claude,
                    own_login: false,
                    poll_usage: true,
                    reports_usage: true,
                    usage_limits: ShownLimits::ALL,
                    options: MobileAgentOptions::Claude(SessionOptions::default()),
                }],
                leader: MobileLeaderSettings {
                    language: "ja".into(),
                    profile: None,
                    model: String::new(),
                    max_workers: 3,
                    ask_opener: true,
                    tiers: MobileWorkerTiers {
                        light_fallbacks: Some(vec![MobileModelTarget {
                            profile: Some("work".parse().unwrap()),
                            model: "sonnet".into(),
                            effort: "high".into(),
                        }]),
                        ..Default::default()
                    },
                    discretion: MobileDiscretionSettings {
                        manage_sessions: true,
                        merge_to_main: true,
                        merge_over_changes: false,
                        remove_worktrees: true,
                        close_issues: true,
                        push: false,
                        force: false,
                        delete_unmerged_branches: false,
                        research_issues: false,
                        design_choices: false,
                    },
                },
                general: MobileGeneralSettings {
                    keep_awake: true,
                    close_successful_commands: true,
                    scratch_dir: String::new(),
                    rename_sessions: true,
                    picker_ghq: true,
                    picker_roots: vec!["~/src".into()],
                    log_commits: 50,
                    diff_lines: 2000,
                    links_shown: 5,
                    links_kept: 100,
                },
                programs: MobileProgramsSettings {
                    shell_custom_command: false,
                    shell_env_count: 1,
                    neovim_custom_command: false,
                    neovim_via_shell: true,
                    neovim_env_count: 0,
                },
                usage_guard: Some(MobileUsageGuardSettings {
                    agents: Some(vec![MobileAgentUsageGuard {
                        agent: Agent::Codex,
                        session_min_left_pct: Some(0),
                        week_min_left_pct: None,
                    }]),
                    enabled: true,
                    session_min_left_pct: 20,
                    week_min_left_pct: 10,
                    action: GuardAction::Fallback,
                    fallback_profile: Some("codex".parse().unwrap()),
                    fallback_profiles: Some(vec!["work".parse().unwrap()]),
                }),
                voice_input: None,
                lessons: Some(MobileLessonsSettings { enabled: true }),
            },
            profile_models: vec![MobileProfileModels {
                profile: "claude".parse().unwrap(),
                label: "Claude Code".into(),
                agent: Agent::Claude,
                models: vec![MobileModelChoice {
                    id: "haiku".into(),
                    name: "Claude Haiku".into(),
                    description: "Fast".into(),
                    efforts: vec!["low".into(), "high".into()],
                    default_effort: Some("high".into()),
                }],
                agent_efforts: vec!["low".into(), "max".into()],
            }],
        }
    }

    #[test]
    fn mobile_settings_asks_and_answers_round_trip_and_classify_mutations() {
        let read = Ask::ReadMobileSettings;
        let patch = Ask::PatchMobileSettings {
            expected_revision: "sha256:abc".into(),
            patch: Box::new(MobileSettingsPatch {
                suggestions: Some(MobileSuggestionsPatch {
                    enabled: Some(false),
                    generator: Set::Clear,
                }),
                ..MobileSettingsPatch::default()
            }),
        };
        assert!(!read.mutates());
        assert!(patch.mutates());
        for ask in [read, patch] {
            assert_eq!(crate::decode::<Ask>(&crate::encode(&ask)).unwrap(), ask);
        }

        let snapshot = sample_snapshot();
        for answer in [
            Answer::MobileSettings(Box::new(snapshot.clone())),
            Answer::MobileSettingsSaved(Box::new(snapshot.clone())),
            Answer::MobileSettingsConflict {
                message: "Settings changed elsewhere; reload before saving".into(),
                current: Box::new(snapshot),
            },
        ] {
            assert_eq!(
                crate::decode::<Answer>(&crate::encode(&answer)).unwrap(),
                answer
            );
        }
    }

    #[test]
    fn the_refiner_crosses_the_wire_and_a_snapshot_without_it_reads_with_none() {
        let mut snapshot = sample_snapshot();
        let target = MobileModelTarget {
            profile: None,
            model: "haiku".into(),
            effort: String::new(),
        };
        for refiner in [None, Some(target.clone())] {
            snapshot.settings.voice_input = Some(MobileVoiceInputSettings { refiner });
            let line = serde_json::to_string(&snapshot).unwrap();
            let back: MobileSettingsSnapshot = serde_json::from_str(&line).unwrap();
            assert_eq!(back, snapshot);
        }
        let mut old = serde_json::to_value(&snapshot).unwrap();
        old["settings"]
            .as_object_mut()
            .unwrap()
            .remove("voice_input");
        let old: MobileSettingsSnapshot = serde_json::from_value(old).unwrap();
        assert_eq!(old.settings.voice_input, None);
        for refiner in [Set::Clear, Set::To(target)] {
            let patch = MobileSettingsPatch {
                voice_input: Some(MobileVoiceInputPatch { refiner }),
                ..Default::default()
            };
            let line = serde_json::to_string(&patch).unwrap();
            assert_eq!(
                serde_json::from_str::<MobileSettingsPatch>(&line).unwrap(),
                patch
            );
        }
    }

    #[test]
    fn missing_agent_reserves_are_absent_in_both_directions() {
        let mut guard = sample_snapshot().settings.usage_guard.unwrap();
        guard.agents = None;
        let wire = serde_json::to_value(&guard).unwrap();
        assert!(wire.get("agents").is_none());
        assert_eq!(
            serde_json::from_value::<MobileUsageGuardSettings>(wire).unwrap(),
            guard
        );
        let patch: MobileUsageGuardPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(patch.agents, None);
        assert!(serde_json::to_value(patch).unwrap().get("agents").is_none());
    }

    #[test]
    fn the_usage_guard_crosses_the_wire_and_a_snapshot_without_it_reads_with_none() {
        let snapshot = sample_snapshot();
        let mut written = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_value::<MobileSettingsSnapshot>(written.clone()).unwrap(),
            snapshot
        );
        written["settings"]
            .as_object_mut()
            .unwrap()
            .remove("usage_guard");
        let old: MobileSettingsSnapshot = serde_json::from_value(written).unwrap();
        assert_eq!(old.settings.usage_guard, None);
        for fallback_profile in [
            Set::Keep,
            Set::Clear,
            Set::To("codex".parse::<ProfileId>().unwrap()),
        ] {
            let patch = MobileSettingsPatch {
                usage_guard: Some(MobileUsageGuardPatch {
                    agents: Some(vec![]),
                    enabled: Some(false),
                    session_min_left_pct: Some(0),
                    week_min_left_pct: None,
                    action: Some(GuardAction::Pause),
                    fallback_profile,
                    fallback_profiles: Some(vec!["work".parse().unwrap()]),
                }),
                ..MobileSettingsPatch::default()
            };
            let line = serde_json::to_string(&patch).unwrap();
            let back: MobileSettingsPatch = serde_json::from_str(&line).unwrap();
            assert_eq!(back, patch, "{line}");
        }
    }

    #[test]
    fn empty_patch_serializes_with_no_fields_and_snapshot_omits_raw_secrets() {
        assert_eq!(
            serde_json::to_string(&MobileSettingsPatch::default()).unwrap(),
            "{}"
        );
        let json = serde_json::to_string(&sample_snapshot()).unwrap();
        assert!(!json.contains("\"env\""));
        assert!(!json.contains("\"home\""));
        assert!(!json.contains("\"command\""));
    }

    #[test]
    fn efforts_cross_the_wire_and_a_snapshot_written_before_them_reads_with_none() {
        let snapshot = sample_snapshot();
        let back: MobileSettingsSnapshot =
            serde_json::from_str(&serde_json::to_string(&snapshot).unwrap()).unwrap();
        assert_eq!(back, snapshot);

        let mut old = serde_json::to_value(&snapshot).unwrap();
        let entry = &mut old["profile_models"][0];
        entry.as_object_mut().unwrap().remove("agent_efforts");
        let model = entry["models"][0].as_object_mut().unwrap();
        for key in ["description", "efforts", "default_effort"] {
            model.remove(key);
        }
        let read: MobileSettingsSnapshot = serde_json::from_value(old).unwrap();
        assert!(read.profile_models[0].agent_efforts.is_empty());
        let model = &read.profile_models[0].models[0];
        assert!(model.efforts.is_empty() && model.description.is_empty());
        assert_eq!(model.default_effort, None);

        let target: MobileModelTarget =
            serde_json::from_str(r#"{"profile":"claude","model":"haiku"}"#).unwrap();
        assert_eq!(target.effort, "");
        let tier = MobileModelTarget {
            effort: "high".into(),
            ..target
        };
        let back: MobileModelTarget =
            serde_json::from_str(&serde_json::to_string(&tier).unwrap()).unwrap();
        assert_eq!(back, tier);
        let patch = MobileAgentProfilePatch {
            id: "claude".parse().unwrap(),
            name: None,
            poll_usage: None,
            usage_limits: None,
            options: None,
            effort: Some(String::new()),
        };
        let line = serde_json::to_string(&patch).unwrap();
        let back: MobileAgentProfilePatch = serde_json::from_str(&line).unwrap();
        assert_eq!(back.effort.as_deref(), Some(""), "{line}");
        let old: MobileAgentProfilePatch = serde_json::from_str(r#"{"id":"claude"}"#).unwrap();
        assert_eq!(old.effort, None);
    }

    #[test]
    fn the_lessons_switch_crosses_the_wire_and_a_snapshot_without_it_reads_with_none() {
        let snapshot = sample_snapshot();
        let line = serde_json::to_string(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_str::<MobileSettingsSnapshot>(&line).unwrap(),
            snapshot
        );
        let mut old = serde_json::to_value(&snapshot).unwrap();
        old["settings"].as_object_mut().unwrap().remove("lessons");
        let old: MobileSettingsSnapshot = serde_json::from_value(old).unwrap();
        assert_eq!(old.settings.lessons, None);
        let patch = MobileSettingsPatch {
            lessons: Some(MobileLessonsPatch {
                enabled: Some(false),
            }),
            ..Default::default()
        };
        let line = serde_json::to_string(&patch).unwrap();
        assert_eq!(
            serde_json::from_str::<MobileSettingsPatch>(&line).unwrap(),
            patch
        );
    }
}
