//! Curated work-machine settings for Android and minimal diffing into a
//! protocol v55 patch.

use tsumugi_model::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, OpenCodeOptions, PiOptions,
    PromptDelivery, SessionOptions, format_rules, parse_rules,
};
use tsumugi_model::profile::ProfileId;
use tsumugi_model::usage::{GuardAction, ShownLimits};
use tsumugi_model::{Agent, Set};
use tsumugi_protocol::{
    MobileAgentOptions, MobileAgentProfile, MobileAgentProfilePatch, MobileAgentUsageGuard,
    MobileDiscretionPatch, MobileDiscretionSettings, MobileGeneralPatch, MobileGeneralSettings,
    MobileLeaderPatch, MobileLeaderSettings, MobileLessonsPatch, MobileMachineSettings,
    MobileModelTarget, MobileProfileModels, MobileProgramsPatch, MobileProgramsSettings,
    MobileSettingsPatch, MobileSettingsSnapshot, MobileSuggestionsPatch, MobileSuggestionsSettings,
    MobileUsageGuardPatch, MobileUsageGuardSettings, MobileVoiceInputPatch,
    MobileVoiceInputSettings,
};

use crate::bots::{EditorChoice, EditorProfile};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineSettingsSnapshot {
    pub revision: String,
    pub settings_error: Option<String>,
    pub settings: MachineSettings,
    /// Startable profiles and their discovered models, shared with Bot editing.
    pub profile_choices: Vec<EditorProfile>,
    /// Whether the work host takes an effort from the phone; false for a host
    /// before protocol 68, whose snapshot names no efforts either.
    pub effort_editable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineSettings {
    pub suggestions: MachineSuggestions,
    pub default_profile: String,
    pub profiles: Vec<MachineAgentProfile>,
    pub leader: MachineLeader,
    pub general: MachineGeneral,
    pub programs: MachinePrograms,
    /// None from a work host that has no usage guard.
    pub usage_guard: Option<MachineUsageGuard>,
    /// None from a work host that corrects no dictation.
    pub voice_input: Option<MachineVoiceInput>,
    /// None from a work host that looks for no lessons.
    #[uniffi(default = None)]
    pub lessons: Option<MachineLessons>,
}

/// Whether the work host looks for lesson candidates at a task's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MachineLessons {
    pub enabled: bool,
}

/// The model that corrects dictated words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineVoiceInput {
    /// None while the work host chooses by itself.
    pub refiner: Option<MachineModelTarget>,
}

impl From<MobileVoiceInputSettings> for MachineVoiceInput {
    fn from(settings: MobileVoiceInputSettings) -> Self {
        Self {
            refiner: settings.refiner.map(Into::into),
        }
    }
}

/// What becomes of a start whose account has too little usage left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MachineGuardAction {
    Ask,
    Fallback,
    Pause,
}

impl From<GuardAction> for MachineGuardAction {
    fn from(action: GuardAction) -> Self {
        match action {
            GuardAction::Ask => Self::Ask,
            GuardAction::Fallback => Self::Fallback,
            GuardAction::Pause => Self::Pause,
        }
    }
}

impl From<MachineGuardAction> for GuardAction {
    fn from(action: MachineGuardAction) -> Self {
        match action {
            MachineGuardAction::Ask => Self::Ask,
            MachineGuardAction::Fallback => Self::Fallback,
            MachineGuardAction::Pause => Self::Pause,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineAgentUsageGuard {
    pub agent_key: String,
    pub session_min_left_pct: Option<u8>,
    pub week_min_left_pct: Option<u8>,
}

/// The guard that holds starts while their account has little usage left. A
/// percentage of 0 leaves that limit out.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineUsageGuard {
    pub enabled: bool,
    pub session_min_left_pct: u8,
    pub week_min_left_pct: u8,
    pub action: MachineGuardAction,
    pub fallback_profile: Option<String>,
    pub fallback_profiles: Option<Vec<String>>,
    #[uniffi(default = None)]
    pub agents: Option<Vec<MachineAgentUsageGuard>>,
}

impl From<MobileUsageGuardSettings> for MachineUsageGuard {
    fn from(guard: MobileUsageGuardSettings) -> Self {
        Self {
            enabled: guard.enabled,
            agents: guard.agents.map(|rows| {
                rows.into_iter()
                    .map(|row| MachineAgentUsageGuard {
                        agent_key: row.agent.key().into(),
                        session_min_left_pct: row.session_min_left_pct,
                        week_min_left_pct: row.week_min_left_pct,
                    })
                    .collect()
            }),
            session_min_left_pct: guard.session_min_left_pct,
            week_min_left_pct: guard.week_min_left_pct,
            action: guard.action.into(),
            fallback_profiles: guard
                .fallback_profiles
                .map(|v| v.into_iter().map(|p| p.to_string()).collect()),
            fallback_profile: guard.fallback_profile.map(|id| id.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineModelTarget {
    pub profile: Option<String>,
    pub model: String,
    /// The effort a worker tier runs at; empty for the profile's own.
    pub effort: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineSuggestions {
    pub enabled: bool,
    pub generator: Option<MachineModelTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineUsageLimits {
    pub session: bool,
    pub week: bool,
    pub models: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineAgentProfile {
    pub id: String,
    pub name: String,
    pub agent_key: String,
    pub agent_label: String,
    pub own_login: bool,
    pub poll_usage: bool,
    pub reports_usage: bool,
    pub usage_limits: MachineUsageLimits,
    pub options: MachineAgentOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MachineAgentOptions {
    Claude {
        model: String,
        effort: String,
        permission_mode: String,
        disallowed_tools: Vec<String>,
        confirm_channel_warning: bool,
    },
    Codex {
        model: String,
        reasoning_effort: String,
        approval_policy: String,
        sandbox_mode: String,
    },
    Pi {
        model: String,
        thinking: String,
        tools: Vec<String>,
    },
    OpenCode {
        model: String,
        agent: String,
        permission_rules: String,
        auto: bool,
    },
    Cursor {
        model: String,
        mode: String,
        sandbox: String,
    },
    Antigravity {
        model: String,
        effort: String,
        mode: String,
        sandbox: bool,
    },
    Generic {
        prompt_delivery: String,
        prompt_flag: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineDiscretion {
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineLeader {
    pub language: String,
    pub profile: Option<String>,
    pub model: String,
    pub max_workers: u32,
    pub ask_opener: bool,
    pub light_fallbacks: Option<Vec<MachineModelTarget>>,
    pub light_tier: Option<MachineModelTarget>,
    pub standard_fallbacks: Option<Vec<MachineModelTarget>>,
    pub standard_tier: Option<MachineModelTarget>,
    pub heavy_fallbacks: Option<Vec<MachineModelTarget>>,
    pub heavy_tier: Option<MachineModelTarget>,
    pub discretion: MachineDiscretion,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachineGeneral {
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MachinePrograms {
    pub shell_custom_command: bool,
    pub shell_env_count: u32,
    pub neovim_custom_command: bool,
    pub neovim_via_shell: bool,
    pub neovim_env_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MachineSettingsOutcome {
    Saved {
        snapshot: MachineSettingsSnapshot,
    },
    Conflict {
        why: String,
        current: MachineSettingsSnapshot,
    },
    Unsupported,
    Failed {
        why: String,
    },
    Unknown {
        why: String,
    },
}

pub(crate) fn editor_profiles_from_mobile(catalog: Vec<MobileProfileModels>) -> Vec<EditorProfile> {
    catalog
        .into_iter()
        .map(|entry| EditorProfile {
            id: entry.profile.to_string(),
            label: entry.label,
            models: entry
                .models
                .into_iter()
                .map(|m| EditorChoice {
                    id: m.id,
                    label: m.name,
                    description: m.description,
                    efforts: m.efforts,
                })
                .collect(),
            agent_efforts: entry.agent_efforts,
            effort_suffixes: tsumugi_model::effort_suffixes(entry.agent).to_vec(),
        })
        .collect()
}

impl MachineSettingsSnapshot {
    /// The snapshot of a host that does (`effort_editable`) or does not
    /// advertise protocol 68; a host that does not names no efforts.
    pub(crate) fn of(snapshot: MobileSettingsSnapshot, effort_editable: bool) -> Self {
        Self {
            effort_editable,
            revision: snapshot.revision,
            settings_error: snapshot.settings_error,
            settings: snapshot.settings.into(),
            profile_choices: editor_profiles_from_mobile(snapshot.profile_models),
        }
    }
}

impl From<MobileMachineSettings> for MachineSettings {
    fn from(settings: MobileMachineSettings) -> Self {
        Self {
            suggestions: settings.suggestions.into(),
            default_profile: settings.default_profile.to_string(),
            profiles: settings.profiles.into_iter().map(Into::into).collect(),
            leader: settings.leader.into(),
            general: settings.general.into(),
            programs: settings.programs.into(),
            usage_guard: settings.usage_guard.map(Into::into),
            voice_input: settings.voice_input.map(Into::into),
            lessons: settings.lessons.map(|lessons| MachineLessons {
                enabled: lessons.enabled,
            }),
        }
    }
}

impl From<MobileModelTarget> for MachineModelTarget {
    fn from(target: MobileModelTarget) -> Self {
        Self {
            profile: target.profile.map(|p| p.to_string()),
            model: target.model,
            effort: target.effort,
        }
    }
}

impl From<MobileSuggestionsSettings> for MachineSuggestions {
    fn from(s: MobileSuggestionsSettings) -> Self {
        Self {
            enabled: s.enabled,
            generator: s.generator.map(Into::into),
        }
    }
}

impl From<MobileAgentProfile> for MachineAgentProfile {
    fn from(p: MobileAgentProfile) -> Self {
        Self {
            id: p.id.to_string(),
            name: p.name,
            agent_key: p.agent.key().to_string(),
            agent_label: p.agent.label().to_string(),
            own_login: p.own_login,
            poll_usage: p.poll_usage,
            reports_usage: p.reports_usage,
            usage_limits: MachineUsageLimits {
                session: p.usage_limits.session,
                week: p.usage_limits.week,
                models: p.usage_limits.models,
            },
            options: p.options.into(),
        }
    }
}

impl From<MobileAgentOptions> for MachineAgentOptions {
    fn from(opts: MobileAgentOptions) -> Self {
        match opts {
            MobileAgentOptions::Claude(o) => Self::Claude {
                model: o.model,
                effort: o.effort,
                permission_mode: o.permission_mode,
                disallowed_tools: o.disallowed_tools,
                confirm_channel_warning: o.confirm_channel_warning,
            },
            MobileAgentOptions::Codex(o) => Self::Codex {
                model: o.model,
                reasoning_effort: o.reasoning_effort,
                approval_policy: o.approval_policy,
                sandbox_mode: o.sandbox_mode,
            },
            MobileAgentOptions::Pi(o) => Self::Pi {
                model: o.model,
                thinking: o.thinking,
                tools: o.tools,
            },
            MobileAgentOptions::OpenCode(o) => Self::OpenCode {
                model: o.model,
                agent: o.agent,
                permission_rules: format_rules(&o.permissions),
                auto: o.auto,
            },
            MobileAgentOptions::Cursor(o) => Self::Cursor {
                model: o.model,
                mode: o.mode,
                sandbox: o.sandbox,
            },
            MobileAgentOptions::Antigravity(o) => Self::Antigravity {
                model: o.model,
                effort: o.effort,
                mode: o.mode,
                sandbox: o.sandbox,
            },
            MobileAgentOptions::Generic(o) => Self::Generic {
                prompt_delivery: match o.prompt {
                    PromptDelivery::Argv => "argv",
                    PromptDelivery::Separated => "separated",
                    PromptDelivery::Flag => "flag",
                    PromptDelivery::Typed => "typed",
                }
                .into(),
                prompt_flag: o.prompt_flag,
            },
        }
    }
}

impl From<MobileDiscretionSettings> for MachineDiscretion {
    fn from(d: MobileDiscretionSettings) -> Self {
        Self {
            manage_sessions: d.manage_sessions,
            merge_to_main: d.merge_to_main,
            merge_over_changes: d.merge_over_changes,
            remove_worktrees: d.remove_worktrees,
            close_issues: d.close_issues,
            push: d.push,
            force: d.force,
            delete_unmerged_branches: d.delete_unmerged_branches,
            research_issues: d.research_issues,
            design_choices: d.design_choices,
        }
    }
}

impl From<MobileLeaderSettings> for MachineLeader {
    fn from(l: MobileLeaderSettings) -> Self {
        Self {
            language: l.language,
            profile: l.profile.map(|p| p.to_string()),
            model: l.model,
            max_workers: l.max_workers,
            ask_opener: l.ask_opener,
            light_fallbacks: l
                .tiers
                .light_fallbacks
                .map(|v| v.into_iter().map(Into::into).collect()),
            light_tier: l.tiers.light.map(Into::into),
            standard_fallbacks: l
                .tiers
                .standard_fallbacks
                .map(|v| v.into_iter().map(Into::into).collect()),
            standard_tier: l.tiers.standard.map(Into::into),
            heavy_fallbacks: l
                .tiers
                .heavy_fallbacks
                .map(|v| v.into_iter().map(Into::into).collect()),
            heavy_tier: l.tiers.heavy.map(Into::into),
            discretion: l.discretion.into(),
        }
    }
}

impl From<MobileGeneralSettings> for MachineGeneral {
    fn from(g: MobileGeneralSettings) -> Self {
        Self {
            keep_awake: g.keep_awake,
            close_successful_commands: g.close_successful_commands,
            scratch_dir: g.scratch_dir,
            rename_sessions: g.rename_sessions,
            picker_ghq: g.picker_ghq,
            picker_roots: g.picker_roots,
            log_commits: g.log_commits,
            diff_lines: g.diff_lines,
            links_shown: g.links_shown,
            links_kept: g.links_kept,
        }
    }
}

impl From<MobileProgramsSettings> for MachinePrograms {
    fn from(p: MobileProgramsSettings) -> Self {
        Self {
            shell_custom_command: p.shell_custom_command,
            shell_env_count: p.shell_env_count,
            neovim_custom_command: p.neovim_custom_command,
            neovim_via_shell: p.neovim_via_shell,
            neovim_env_count: p.neovim_env_count,
        }
    }
}

fn parse_profile_id(value: &str) -> Result<ProfileId, String> {
    value.parse::<ProfileId>().map_err(|e| e.to_string())
}

fn parse_target(target: &MachineModelTarget) -> Result<MobileModelTarget, String> {
    let profile = match target
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => Some(parse_profile_id(id)?),
        None => None,
    };
    Ok(MobileModelTarget {
        profile,
        model: target.model.trim().to_string(),
        effort: target.effort.trim().to_string(),
    })
}

fn to_mobile_options(options: &MachineAgentOptions) -> Result<MobileAgentOptions, String> {
    Ok(match options {
        MachineAgentOptions::Claude {
            model,
            effort,
            permission_mode,
            disallowed_tools,
            confirm_channel_warning,
        } => MobileAgentOptions::Claude(SessionOptions {
            model: model.clone(),
            effort: effort.trim().to_string(),
            permission_mode: permission_mode.clone(),
            disallowed_tools: disallowed_tools.clone(),
            read_only: None,
            writable: Vec::new(),
            confirm_channel_warning: *confirm_channel_warning,
        }),
        MachineAgentOptions::Codex {
            model,
            reasoning_effort,
            approval_policy,
            sandbox_mode,
        } => MobileAgentOptions::Codex(CodexOptions {
            model: model.clone(),
            reasoning_effort: reasoning_effort.clone(),
            approval_policy: approval_policy.clone(),
            sandbox_mode: sandbox_mode.clone(),
        }),
        MachineAgentOptions::Pi {
            model,
            thinking,
            tools,
        } => MobileAgentOptions::Pi(PiOptions {
            model: model.clone(),
            thinking: thinking.clone(),
            tools: tools.clone(),
        }),
        MachineAgentOptions::OpenCode {
            model,
            agent,
            permission_rules,
            auto,
        } => MobileAgentOptions::OpenCode(OpenCodeOptions {
            model: model.clone(),
            agent: agent.clone(),
            permissions: parse_rules(permission_rules),
            auto: *auto,
        }),
        MachineAgentOptions::Cursor {
            model,
            mode,
            sandbox,
        } => MobileAgentOptions::Cursor(CursorOptions {
            model: model.clone(),
            mode: mode.clone(),
            sandbox: sandbox.clone(),
        }),
        MachineAgentOptions::Antigravity {
            model,
            effort,
            mode,
            sandbox,
        } => MobileAgentOptions::Antigravity(AntigravityOptions {
            model: model.clone(),
            effort: effort.clone(),
            mode: mode.clone(),
            sandbox: *sandbox,
        }),
        MachineAgentOptions::Generic {
            prompt_delivery,
            prompt_flag,
        } => {
            let prompt = match prompt_delivery.as_str() {
                "argv" => PromptDelivery::Argv,
                "separated" => PromptDelivery::Separated,
                "flag" => PromptDelivery::Flag,
                "typed" => PromptDelivery::Typed,
                other => return Err(format!("invalid prompt delivery `{other}`")),
            };
            MobileAgentOptions::Generic(GenericOptions {
                prompt,
                prompt_flag: prompt_flag.clone(),
                model: String::new(),
            })
        }
    })
}

fn diff_fallbacks(
    was: &Option<Vec<MachineModelTarget>>,
    next: &Option<Vec<MachineModelTarget>>,
) -> Result<Option<Vec<MobileModelTarget>>, String> {
    if was == next {
        return Ok(None);
    }
    next.as_ref()
        .map(|v| v.iter().map(parse_target).collect())
        .transpose()
}

fn diff_target(
    was: &Option<MachineModelTarget>,
    next: &Option<MachineModelTarget>,
) -> Result<Set<MobileModelTarget>, String> {
    if was == next {
        return Ok(Set::Keep);
    }
    match next {
        None => Ok(Set::Clear),
        Some(target) => Ok(Set::To(parse_target(target)?)),
    }
}

/// Compute the minimal protocol patch carrying only fields that changed from `was` to `next`.
pub(crate) fn diff_machine_settings(
    was: &MachineSettings,
    next: &MachineSettings,
    effort_editable: bool,
) -> Result<MobileSettingsPatch, String> {
    let mut patch = MobileSettingsPatch::default();

    if was.suggestions != next.suggestions {
        let mut s = MobileSuggestionsPatch::default();
        if was.suggestions.enabled != next.suggestions.enabled {
            s.enabled = Some(next.suggestions.enabled);
        }
        s.generator = diff_target(&was.suggestions.generator, &next.suggestions.generator)?;
        if s != MobileSuggestionsPatch::default() {
            patch.suggestions = Some(s);
        }
    }

    if let (Some(was), Some(next)) = (&was.voice_input, &next.voice_input)
        && was != next
    {
        patch.voice_input = Some(MobileVoiceInputPatch {
            refiner: diff_target(&was.refiner, &next.refiner)?,
        });
    }

    if let (Some(was), Some(next)) = (&was.lessons, &next.lessons)
        && was != next
    {
        patch.lessons = Some(MobileLessonsPatch {
            enabled: Some(next.enabled),
        });
    }

    if was.default_profile != next.default_profile {
        patch.default_profile = Some(parse_profile_id(&next.default_profile)?);
    }

    for next_profile in &next.profiles {
        let Some(was_profile) = was.profiles.iter().find(|p| p.id == next_profile.id) else {
            continue;
        };
        if was_profile == next_profile {
            continue;
        }
        let mut p = MobileAgentProfilePatch {
            id: parse_profile_id(&next_profile.id)?,
            name: None,
            poll_usage: None,
            usage_limits: None,
            options: None,
            effort: None,
        };
        if was_profile.name != next_profile.name {
            p.name = Some(next_profile.name.clone());
        }
        if was_profile.poll_usage != next_profile.poll_usage {
            p.poll_usage = Some(next_profile.poll_usage);
        }
        if was_profile.usage_limits != next_profile.usage_limits {
            p.usage_limits = Some(ShownLimits {
                session: next_profile.usage_limits.session,
                week: next_profile.usage_limits.week,
                models: next_profile.usage_limits.models,
            });
        }
        if was_profile.options != next_profile.options {
            p.options = Some(to_mobile_options(&next_profile.options)?);
            // To a host that speaks 68 the whole effort is named, so an empty
            // one clears it; to an older host the options alone are sent.
            if let (true, MachineAgentOptions::Claude { effort, .. }) =
                (effort_editable, &next_profile.options)
            {
                p.effort = Some(effort.trim().to_string());
            }
        }
        if p.name.is_some()
            || p.poll_usage.is_some()
            || p.usage_limits.is_some()
            || p.options.is_some()
        {
            patch.profiles.push(p);
        }
    }

    if was.leader != next.leader {
        let mut l = MobileLeaderPatch::default();
        if was.leader.language != next.leader.language {
            l.language = Some(next.leader.language.clone());
        }
        if was.leader.profile != next.leader.profile {
            l.profile = match next
                .leader
                .profile
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(id) => Set::To(parse_profile_id(id)?),
                None => Set::Clear,
            };
        }
        if was.leader.model != next.leader.model {
            l.model = Some(next.leader.model.clone());
        }
        if was.leader.max_workers != next.leader.max_workers {
            l.max_workers = Some(next.leader.max_workers);
        }
        if was.leader.ask_opener != next.leader.ask_opener {
            l.ask_opener = Some(next.leader.ask_opener);
        }
        l.light_fallbacks =
            diff_fallbacks(&was.leader.light_fallbacks, &next.leader.light_fallbacks)?;
        l.light = diff_target(&was.leader.light_tier, &next.leader.light_tier)?;
        l.standard_fallbacks = diff_fallbacks(
            &was.leader.standard_fallbacks,
            &next.leader.standard_fallbacks,
        )?;
        l.standard = diff_target(&was.leader.standard_tier, &next.leader.standard_tier)?;
        l.heavy_fallbacks =
            diff_fallbacks(&was.leader.heavy_fallbacks, &next.leader.heavy_fallbacks)?;
        l.heavy = diff_target(&was.leader.heavy_tier, &next.leader.heavy_tier)?;
        if was.leader.discretion != next.leader.discretion {
            let wd = &was.leader.discretion;
            let nd = &next.leader.discretion;
            let mut dp = MobileDiscretionPatch::default();
            if wd.manage_sessions != nd.manage_sessions {
                dp.manage_sessions = Some(nd.manage_sessions);
            }
            if wd.merge_to_main != nd.merge_to_main {
                dp.merge_to_main = Some(nd.merge_to_main);
            }
            if wd.merge_over_changes != nd.merge_over_changes {
                dp.merge_over_changes = Some(nd.merge_over_changes);
            }
            if wd.remove_worktrees != nd.remove_worktrees {
                dp.remove_worktrees = Some(nd.remove_worktrees);
            }
            if wd.close_issues != nd.close_issues {
                dp.close_issues = Some(nd.close_issues);
            }
            if wd.push != nd.push {
                dp.push = Some(nd.push);
            }
            if wd.force != nd.force {
                dp.force = Some(nd.force);
            }
            if wd.delete_unmerged_branches != nd.delete_unmerged_branches {
                dp.delete_unmerged_branches = Some(nd.delete_unmerged_branches);
            }
            if wd.research_issues != nd.research_issues {
                dp.research_issues = Some(nd.research_issues);
            }
            if wd.design_choices != nd.design_choices {
                dp.design_choices = Some(nd.design_choices);
            }
            if dp != MobileDiscretionPatch::default() {
                l.discretion = Some(dp);
            }
        }
        if l != MobileLeaderPatch::default() {
            patch.leader = Some(l);
        }
    }

    if was.general != next.general {
        let mut g = MobileGeneralPatch::default();
        if was.general.keep_awake != next.general.keep_awake {
            g.keep_awake = Some(next.general.keep_awake);
        }
        if was.general.close_successful_commands != next.general.close_successful_commands {
            g.close_successful_commands = Some(next.general.close_successful_commands);
        }
        if was.general.scratch_dir != next.general.scratch_dir {
            g.scratch_dir = Some(next.general.scratch_dir.clone());
        }
        if was.general.rename_sessions != next.general.rename_sessions {
            g.rename_sessions = Some(next.general.rename_sessions);
        }
        if was.general.picker_ghq != next.general.picker_ghq {
            g.picker_ghq = Some(next.general.picker_ghq);
        }
        if was.general.picker_roots != next.general.picker_roots {
            g.picker_roots = Some(next.general.picker_roots.clone());
        }
        if was.general.log_commits != next.general.log_commits {
            g.log_commits = Some(next.general.log_commits);
        }
        if was.general.diff_lines != next.general.diff_lines {
            g.diff_lines = Some(next.general.diff_lines);
        }
        if was.general.links_shown != next.general.links_shown {
            g.links_shown = Some(next.general.links_shown);
        }
        if was.general.links_kept != next.general.links_kept {
            g.links_kept = Some(next.general.links_kept);
        }
        if g != MobileGeneralPatch::default() {
            patch.general = Some(g);
        }
    }

    if was.programs.neovim_via_shell != next.programs.neovim_via_shell {
        patch.programs = Some(MobileProgramsPatch {
            neovim_via_shell: Some(next.programs.neovim_via_shell),
        });
    }

    if let (Some(was), Some(next)) = (&was.usage_guard, &next.usage_guard)
        && was != next
    {
        let changed = |was: u8, next: u8| (was != next).then_some(next);
        patch.usage_guard = Some(MobileUsageGuardPatch {
            agents: match (&was.agents, &next.agents) {
                (Some(old), Some(rows)) if old != rows => Some(
                    rows.iter()
                        .map(|row| {
                            let agent = Agent::parse(&row.agent_key)
                                .ok_or_else(|| format!("Unknown agent: {}", row.agent_key))?;
                            Ok(MobileAgentUsageGuard {
                                agent,
                                session_min_left_pct: row.session_min_left_pct,
                                week_min_left_pct: row.week_min_left_pct,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                ),
                _ => None,
            },
            enabled: (was.enabled != next.enabled).then_some(next.enabled),
            session_min_left_pct: changed(was.session_min_left_pct, next.session_min_left_pct),
            week_min_left_pct: changed(was.week_min_left_pct, next.week_min_left_pct),
            action: (was.action != next.action).then(|| next.action.into()),
            fallback_profiles: if was.fallback_profiles != next.fallback_profiles {
                next.fallback_profiles
                    .as_ref()
                    .map(|v| {
                        v.iter()
                            .map(|s| parse_profile_id(s))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?
            } else {
                None
            },
            fallback_profile: match &next.fallback_profile {
                same if *same == was.fallback_profile => Set::Keep,
                None => Set::Clear,
                Some(id) => Set::To(parse_profile_id(id)?),
            },
        });
    }

    Ok(patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MachineSettings {
        MachineSettings {
            suggestions: MachineSuggestions {
                enabled: true,
                generator: None,
            },
            default_profile: "claude".into(),
            profiles: vec![MachineAgentProfile {
                id: "claude".into(),
                name: "Claude".into(),
                agent_key: "claude".into(),
                agent_label: "Claude Code".into(),
                own_login: false,
                poll_usage: true,
                reports_usage: true,
                usage_limits: MachineUsageLimits {
                    session: true,
                    week: true,
                    models: true,
                },
                options: MachineAgentOptions::Claude {
                    model: String::new(),
                    effort: String::new(),
                    permission_mode: String::new(),
                    disallowed_tools: Vec::new(),
                    confirm_channel_warning: true,
                },
            }],
            leader: MachineLeader {
                language: String::new(),
                profile: None,
                model: String::new(),
                max_workers: 2,
                ask_opener: true,
                light_fallbacks: Some(vec![]),
                light_tier: None,
                standard_fallbacks: Some(vec![]),
                standard_tier: None,
                heavy_fallbacks: Some(vec![]),
                heavy_tier: None,
                discretion: MachineDiscretion {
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
            general: MachineGeneral {
                keep_awake: true,
                close_successful_commands: true,
                scratch_dir: String::new(),
                rename_sessions: true,
                picker_ghq: true,
                picker_roots: Vec::new(),
                log_commits: 50,
                diff_lines: 2000,
                links_shown: 5,
                links_kept: 100,
            },
            programs: MachinePrograms {
                shell_custom_command: false,
                shell_env_count: 0,
                neovim_custom_command: false,
                neovim_via_shell: false,
                neovim_env_count: 0,
            },
            usage_guard: Some(MachineUsageGuard {
                agents: Some(vec![]),
                enabled: true,
                session_min_left_pct: 20,
                week_min_left_pct: 10,
                action: MachineGuardAction::Ask,
                fallback_profile: Some("codex".into()),
                fallback_profiles: Some(vec![]),
            }),
            voice_input: Some(MachineVoiceInput { refiner: None }),
            lessons: Some(MachineLessons { enabled: true }),
        }
    }

    #[test]
    fn looking_for_lessons_is_turned_off_only_where_the_host_looks_for_them() {
        let was = sample();
        let mut next = was.clone();
        next.lessons = Some(MachineLessons { enabled: false });
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(
            patch,
            MobileSettingsPatch {
                lessons: Some(MobileLessonsPatch {
                    enabled: Some(false),
                }),
                ..Default::default()
            }
        );
        next.lessons = None;
        let old = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(old, MobileSettingsPatch::default());
    }

    #[test]
    fn ordered_alternatives_send_explicit_empty_lists_on_removal() {
        let mut was = sample();
        was.leader.light_fallbacks = Some(vec![MachineModelTarget {
            profile: Some("work".into()),
            model: "opus".into(),
            effort: "high".into(),
        }]);
        was.usage_guard.as_mut().unwrap().fallback_profiles = Some(vec!["work".into()]);
        let next = sample();
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(patch.leader.unwrap().light_fallbacks, Some(vec![]));
        assert_eq!(patch.usage_guard.unwrap().fallback_profiles, Some(vec![]));
    }

    #[test]
    fn agent_reserves_diff_only_for_hosts_that_sent_them() {
        let mut was = sample();
        let mut next = was.clone();
        let row = MachineAgentUsageGuard {
            agent_key: "codex".into(),
            session_min_left_pct: Some(0),
            week_min_left_pct: None,
        };
        next.usage_guard.as_mut().unwrap().agents = Some(vec![row.clone()]);
        let diff = |a: &MachineSettings, b: &MachineSettings| {
            diff_machine_settings(a, b, true)
                .unwrap()
                .usage_guard
                .unwrap()
                .agents
        };
        assert_eq!(
            diff(&was, &next),
            Some(vec![MobileAgentUsageGuard {
                agent: Agent::Codex,
                session_min_left_pct: Some(0),
                week_min_left_pct: None
            }])
        );
        assert_eq!(diff(&next, &was), Some(vec![]));
        next.usage_guard.as_mut().unwrap().agents = Some(vec![MachineAgentUsageGuard {
            agent_key: "unknown".into(),
            ..row
        }]);
        assert!(diff_machine_settings(&was, &next, true).is_err());
        was.usage_guard.as_mut().unwrap().agents = None;
        next.usage_guard.as_mut().unwrap().enabled = false;
        assert_eq!(diff(&was, &next), None);
    }

    #[test]
    fn the_usage_guard_is_patched_by_what_changed() {
        let was = sample();
        let mut next = was.clone();
        let guard = next.usage_guard.as_mut().unwrap();
        guard.week_min_left_pct = 0;
        guard.action = MachineGuardAction::Pause;
        guard.fallback_profile = None;
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(
            patch,
            MobileSettingsPatch {
                usage_guard: Some(MobileUsageGuardPatch {
                    week_min_left_pct: Some(0),
                    action: Some(GuardAction::Pause),
                    fallback_profile: Set::Clear,
                    ..Default::default()
                }),
                ..Default::default()
            }
        );
        // A host without the guard is sent nothing of it.
        next.usage_guard = None;
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(patch, MobileSettingsPatch::default());
    }

    #[test]
    fn the_model_that_corrects_dictation_is_set_and_cleared_only_where_the_host_has_one() {
        let was = sample();
        let mut next = was.clone();
        next.voice_input = Some(MachineVoiceInput {
            refiner: Some(MachineModelTarget {
                profile: None,
                model: "haiku".into(),
                effort: String::new(),
            }),
        });
        let refiner = |patch: MobileSettingsPatch| patch.voice_input.unwrap().refiner;
        let set = diff_machine_settings(&was, &next, true).unwrap();
        assert!(matches!(refiner(set), Set::To(target) if target.model == "haiku"));
        let cleared = diff_machine_settings(&next, &was, true).unwrap();
        assert_eq!(refiner(cleared), Set::Clear);
        next.voice_input = None;
        let old = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(old, MobileSettingsPatch::default());
    }

    #[test]
    fn diff_emits_only_the_single_changed_field() {
        let was = sample();
        let mut next = was.clone();
        next.leader.discretion.push = true;
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(patch.suggestions, None);
        assert_eq!(patch.default_profile, None);
        assert!(patch.profiles.is_empty());
        assert_eq!(patch.general, None);
        assert_eq!(patch.programs, None);
        let leader = patch.leader.unwrap();
        assert_eq!(leader.max_workers, None);
        let discretion = leader.discretion.unwrap();
        assert_eq!(discretion.push, Some(true));
        assert_eq!(discretion.force, None);
    }

    #[test]
    fn diff_of_identical_settings_is_empty() {
        let was = sample();
        assert_eq!(
            diff_machine_settings(&was, &was, true).unwrap(),
            MobileSettingsPatch::default()
        );
    }

    fn claude_with_effort(settings: &mut MachineSettings, effort: &str) {
        let MachineAgentOptions::Claude { effort: e, .. } = &mut settings.profiles[0].options
        else {
            unreachable!()
        };
        *e = effort.into();
    }

    #[test]
    fn clearing_a_claude_effort_names_it_empty_only_to_a_host_that_takes_efforts() {
        let mut was = sample();
        claude_with_effort(&mut was, "high");
        let mut next = was.clone();
        claude_with_effort(&mut next, "");
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        assert_eq!(patch.profiles[0].effort.as_deref(), Some(""));
        let patch = diff_machine_settings(&was, &next, false).unwrap();
        assert_eq!(patch.profiles[0].effort, None);
    }

    #[test]
    fn a_worker_tier_s_effort_is_sent_trimmed() {
        let was = sample();
        let mut next = was.clone();
        next.leader.heavy_tier = Some(MachineModelTarget {
            profile: Some("claude".into()),
            model: "opus".into(),
            effort: " high ".into(),
        });
        let patch = diff_machine_settings(&was, &next, true).unwrap();
        let Set::To(target) = patch.leader.unwrap().heavy else {
            panic!("expected the heavy tier to be set");
        };
        assert_eq!(target.effort, "high");
    }

    #[test]
    fn a_snapshot_names_the_efforts_a_model_takes_and_an_old_host_s_names_none() {
        let wire = |efforts: &[&str]| MobileSettingsSnapshot {
            revision: "missing".into(),
            settings_error: None,
            settings: serde_json::from_value(serde_json::json!({
                "suggestions": {"enabled": true},
                "default_profile": "claude",
                "profiles": [],
                "leader": {
                    "language": "", "model": "", "max_workers": 2, "ask_opener": true,
                    "tiers": {},
                    "discretion": {
                        "manage_sessions": true, "merge_to_main": true,
                        "merge_over_changes": false, "remove_worktrees": true,
                        "close_issues": true, "push": false, "force": false,
                        "delete_unmerged_branches": false, "research_issues": false,
                        "design_choices": false
                    }
                },
                "general": {
                    "keep_awake": true, "close_successful_commands": true,
                    "scratch_dir": "", "rename_sessions": true, "picker_ghq": true,
                    "picker_roots": [], "log_commits": 50, "diff_lines": 2000,
                    "links_shown": 5, "links_kept": 100
                },
                "programs": {
                    "shell_custom_command": false, "shell_env_count": 0,
                    "neovim_custom_command": false, "neovim_via_shell": false,
                    "neovim_env_count": 0
                }
            }))
            .unwrap(),
            profile_models: vec![MobileProfileModels {
                profile: "claude".parse().unwrap(),
                label: "Claude".into(),
                agent: tsumugi_model::Agent::Claude,
                models: vec![tsumugi_protocol::MobileModelChoice {
                    id: "opus".into(),
                    name: "Opus".into(),
                    description: "Strongest".into(),
                    efforts: efforts.iter().map(|e| e.to_string()).collect(),
                    default_effort: None,
                }],
                agent_efforts: efforts.iter().map(|e| e.to_string()).collect(),
            }],
        };
        let new = MachineSettingsSnapshot::of(wire(&["low", "high"]), true);
        let choice = &new.profile_choices[0].models[0];
        assert_eq!(choice.efforts, ["low", "high"]);
        assert_eq!(choice.description, "Strongest");
        assert_eq!(new.profile_choices[0].agent_efforts, ["low", "high"]);
        assert!(new.effort_editable);
        assert!(new.profile_choices[0].effort_suffixes.is_empty());

        let mut agy = wire(&["low", "high"]);
        agy.profile_models[0].agent = tsumugi_model::Agent::Antigravity;
        let agy = MachineSettingsSnapshot::of(agy, true);
        assert!(
            agy.profile_choices[0]
                .effort_suffixes
                .iter()
                .any(|s| s == "-high")
        );

        // What an old host sends has no efforts, and the phone offers none.
        let old = MachineSettingsSnapshot::of(wire(&[]), false);
        assert!(old.profile_choices[0].models[0].efforts.is_empty());
        assert!(old.profile_choices[0].agent_efforts.is_empty());
        assert!(!old.effort_editable);
    }
}
