//! Curated work-machine settings for Android: conflict-checked partial patching
//! sharing `settings.lock` with desktop `save_settings_checked`.

use std::path::Path;

use sha2::{Digest, Sha256};
use tsumugi_core::settings::{
    AgentUsageGuard, Discretion, Refiner, Settings, Suggester, WorkerTier,
};
use tsumugi_model::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, OpenCodeOptions, OpenCodeRule,
    PiOptions, SessionOptions,
};
use tsumugi_model::profile::{AgentOptions, ProfileId};
use tsumugi_model::{ProfileModels, Set, agent_efforts, effort_fits};
use tsumugi_protocol::{
    Answer, ConfigFile, FileText, MobileAgentOptions, MobileAgentProfile, MobileAgentProfilePatch,
    MobileAgentUsageGuard, MobileDiscretionPatch, MobileDiscretionSettings, MobileGeneralPatch,
    MobileGeneralSettings, MobileLeaderPatch, MobileLeaderSettings, MobileLessonsPatch,
    MobileLessonsSettings, MobileMachineSettings, MobileModelChoice, MobileModelTarget,
    MobileProfileModels, MobileProgramsPatch, MobileProgramsSettings, MobileSettingsPatch,
    MobileSettingsSnapshot, MobileSuggestionsPatch, MobileSuggestionsSettings,
    MobileUsageGuardPatch, MobileUsageGuardSettings, MobileVoiceInputPatch,
    MobileVoiceInputSettings, MobileWorkerTiers,
};

use crate::settings;
use crate::watch::Watched;

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Opaque fingerprint of `settings.toml`'s contents, used to detect concurrent
/// edits without transmitting the raw file to Android.
pub(crate) fn revision_of(text: &FileText) -> String {
    match text {
        FileText::Missing => "missing".to_string(),
        FileText::Read { text } => format!("sha256:{}", sha256_hex(text.as_bytes())),
        FileText::Unreadable { error } => {
            format!("unreadable:{}", sha256_hex(error.as_bytes()))
        }
    }
}

/// Read the work machine's curated settings snapshot.
pub(crate) fn read(watched: &Watched) -> Result<Answer, String> {
    let catalog = watched.host().work().profile_models().to_vec();
    let path = settings::path();
    let snapshot = snapshot_from(&crate::config::file(&path), &catalog);
    Ok(Answer::MobileSettings(Box::new(snapshot)))
}

/// Apply a partial patch to `settings.toml` if its revision fingerprint still matches.
pub(crate) fn patch(
    watched: &Watched,
    expected_revision: String,
    patch: MobileSettingsPatch,
) -> Result<Answer, String> {
    let catalog = watched.host().work().profile_models().to_vec();
    let path = settings::path();
    patch_at(&path, &catalog, expected_revision, patch, |next| {
        settings::set(next)
    })
}

fn patch_at(
    path: &Path,
    catalog: &[ProfileModels],
    expected_revision: String,
    patch: MobileSettingsPatch,
    persist: impl FnOnce(Settings) -> Result<(), String>,
) -> Result<Answer, String> {
    std::fs::create_dir_all(path.parent().ok_or("Settings path has no parent")?)
        .map_err(|e| e.to_string())?;
    use tsumugi_sys::fs::OpenOptionsExt;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;

    let file = crate::config::file(path);
    let current_revision = revision_of(&file.text);
    if current_revision != expected_revision {
        let current = snapshot_from(&file, catalog);
        return Ok(Answer::MobileSettingsConflict {
            message: "Settings changed elsewhere; reload before saving".into(),
            current: Box::new(current),
        });
    }

    let mut next = settings::read(&file)
        .map_err(|error| format!("{error}. Fix the configuration file before saving settings"))?;
    apply_patch(&mut next, catalog, patch)?;
    persist(next)?;

    let updated = snapshot_from(&crate::config::file(path), catalog);
    Ok(Answer::MobileSettingsSaved(Box::new(updated)))
}

fn snapshot_from(file: &ConfigFile, catalog: &[ProfileModels]) -> MobileSettingsSnapshot {
    let revision = revision_of(&file.text);
    let (settings, settings_error) = match settings::read(file) {
        Ok(loaded) => (loaded, None),
        Err(error) => (settings::current(), Some(error)),
    };
    let curated = curate(&settings);
    let profile_models = curate_catalog(&settings, catalog);
    MobileSettingsSnapshot {
        revision,
        settings_error,
        settings: curated,
        profile_models,
    }
}

fn curate(settings: &Settings) -> MobileMachineSettings {
    MobileMachineSettings {
        suggestions: MobileSuggestionsSettings {
            enabled: settings.suggestions.enabled,
            generator: settings
                .suggestions
                .generator
                .as_ref()
                .map(|g| MobileModelTarget {
                    profile: g.profile.clone(),
                    model: g.model.clone(),
                    effort: String::new(),
                }),
        },
        default_profile: settings.profile.clone(),
        profiles: settings
            .profiles
            .iter()
            .map(|profile| {
                let agent = profile.agent();
                let reports_usage = tsumugi_agents::adapter(agent).capabilities().usage_limits;
                MobileAgentProfile {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    agent,
                    own_login: profile.home.is_some(),
                    poll_usage: profile.poll_usage,
                    reports_usage,
                    usage_limits: profile.usage_limits,
                    options: MobileAgentOptions::from(&profile.options),
                }
            })
            .collect(),
        leader: MobileLeaderSettings {
            language: settings.language.clone(),
            profile: settings.leader.profile.clone(),
            model: settings.leader.model.clone(),
            max_workers: settings.leader.max_workers,
            ask_opener: settings.delegation.ask_opener,
            tiers: MobileWorkerTiers {
                light: settings.worker_tiers.light.as_ref().map(curate_tier),
                light_fallbacks: Some(curate_fallbacks(settings.worker_tiers.light.as_ref())),
                standard: settings.worker_tiers.standard.as_ref().map(curate_tier),
                standard_fallbacks: Some(curate_fallbacks(settings.worker_tiers.standard.as_ref())),
                heavy: settings.worker_tiers.heavy.as_ref().map(curate_tier),
                heavy_fallbacks: Some(curate_fallbacks(settings.worker_tiers.heavy.as_ref())),
            },
            discretion: MobileDiscretionSettings {
                manage_sessions: settings.leader.discretion.manage_sessions == Discretion::Decide,
                merge_to_main: settings.leader.discretion.merge_to_main == Discretion::Decide,
                merge_over_changes: settings.leader.discretion.merge_over_changes
                    == Discretion::Decide,
                remove_worktrees: settings.leader.discretion.remove_worktrees == Discretion::Decide,
                close_issues: settings.leader.discretion.close_issues == Discretion::Decide,
                push: settings.leader.discretion.push == Discretion::Decide,
                force: settings.leader.discretion.force == Discretion::Decide,
                delete_unmerged_branches: settings.leader.discretion.delete_unmerged_branches
                    == Discretion::Decide,
                research_issues: settings.leader.discretion.research_issues == Discretion::Decide,
                design_choices: settings.leader.discretion.design_choices == Discretion::Decide,
            },
        },
        general: MobileGeneralSettings {
            keep_awake: settings.keep_awake,
            close_successful_commands: settings.close_successful_commands,
            scratch_dir: settings.scratch_dir.clone(),
            rename_sessions: settings.rename_sessions,
            picker_ghq: settings.picker.ghq,
            picker_roots: settings.picker.roots.clone(),
            log_commits: settings.details.log_commits as u32,
            diff_lines: settings.details.diff_lines as u32,
            links_shown: settings.details.links_shown as u32,
            links_kept: settings.details.links_kept as u32,
        },
        programs: MobileProgramsSettings {
            shell_custom_command: !settings.shell.command.is_empty(),
            shell_env_count: settings.shell.env.len() as u32,
            neovim_custom_command: !settings.neovim.command.is_empty(),
            neovim_via_shell: settings.neovim.via_shell,
            neovim_env_count: settings.neovim.env.len() as u32,
        },
        usage_guard: Some({
            let guard = &settings.governor.usage_guard;
            MobileUsageGuardSettings {
                agents: Some(
                    guard
                        .agents
                        .iter()
                        .enumerate()
                        // The last entry for an agent wins, and a patch refuses doubles.
                        .filter(|(at, row)| {
                            guard.agents[at + 1..].iter().all(|r| r.agent != row.agent)
                        })
                        .map(|(_, row)| MobileAgentUsageGuard {
                            agent: row.agent,
                            session_min_left_pct: row.session_min_left_pct,
                            week_min_left_pct: row.week_min_left_pct,
                        })
                        .collect(),
                ),
                enabled: guard.enabled,
                session_min_left_pct: guard.session_min_left_pct,
                week_min_left_pct: guard.week_min_left_pct,
                action: guard.action,
                fallback_profile: guard.fallback_profile.clone(),
                fallback_profiles: Some(guard.fallback_profiles.clone()),
            }
        }),
        voice_input: Some(MobileVoiceInputSettings {
            refiner: settings
                .voice_input
                .refiner
                .as_ref()
                .map(|r| MobileModelTarget {
                    profile: r.profile.clone(),
                    model: r.model.clone(),
                    effort: String::new(),
                }),
        }),
        lessons: Some(MobileLessonsSettings {
            enabled: settings.lessons.enabled,
        }),
    }
}

fn curate_fallbacks(tier: Option<&WorkerTier>) -> Vec<MobileModelTarget> {
    tier.into_iter()
        .flat_map(|t| &t.fallbacks)
        .map(|f| MobileModelTarget {
            profile: Some(f.profile.clone()),
            model: f.model.clone(),
            effort: f.effort.clone(),
        })
        .collect()
}

fn curate_tier(tier: &WorkerTier) -> MobileModelTarget {
    MobileModelTarget {
        profile: tier.profile.clone(),
        model: tier.model.clone(),
        effort: tier.effort.clone(),
    }
}

fn curate_catalog(settings: &Settings, catalog: &[ProfileModels]) -> Vec<MobileProfileModels> {
    tsumugi_core::profiles::startable(settings)
        .into_iter()
        .map(|profile| {
            let agent = profile.agent();
            let label = tsumugi_core::profiles::offered_as(&profile);
            let models = catalog
                .iter()
                .find(|entry| entry.profile == profile.id && entry.agent == agent)
                .and_then(|entry| entry.models.as_deref())
                .unwrap_or_default()
                .iter()
                .map(|model| MobileModelChoice {
                    id: model.id.clone(),
                    name: model.name.clone(),
                    description: model.description.clone(),
                    efforts: model.efforts.clone(),
                    default_effort: model.default_effort.clone(),
                })
                .collect();
            MobileProfileModels {
                profile: profile.id,
                label,
                agent,
                models,
                agent_efforts: agent_efforts(agent).iter().map(|e| e.to_string()).collect(),
            }
        })
        .collect()
}

fn apply_patch(
    settings: &mut Settings,
    catalog: &[ProfileModels],
    patch: MobileSettingsPatch,
) -> Result<(), String> {
    if let Some(guard) = patch.usage_guard {
        apply_usage_guard(settings, guard)?;
    }
    if let Some(suggestions) = patch.suggestions {
        apply_suggestions(settings, suggestions)?;
    }
    if let Some(default_profile) = patch.default_profile {
        tsumugi_core::profiles::make_default(settings, &default_profile)?;
    }
    for profile_patch in patch.profiles {
        apply_profile(settings, catalog, profile_patch)?;
    }
    if let Some(leader) = patch.leader {
        apply_leader(settings, catalog, leader)?;
    }
    if let Some(general) = patch.general {
        apply_general(settings, general)?;
    }
    if let Some(programs) = patch.programs {
        apply_programs(settings, programs);
    }
    if let Some(voice_input) = patch.voice_input {
        apply_voice_input(settings, voice_input)?;
    }
    if let Some(MobileLessonsPatch {
        enabled: Some(enabled),
    }) = patch.lessons
    {
        settings.lessons.enabled = enabled;
    }
    Ok(())
}

fn apply_usage_guard(settings: &mut Settings, patch: MobileUsageGuardPatch) -> Result<(), String> {
    let validate = |session: Option<u8>, week: Option<u8>| {
        for percentage in [session, week].into_iter().flatten() {
            if percentage > 100 {
                return Err(format!("{percentage}% is more than all of a limit"));
            }
        }
        Ok(())
    };
    validate(patch.session_min_left_pct, patch.week_min_left_pct)?;
    let mut seen = std::collections::HashSet::new();
    for row in patch.agents.iter().flatten() {
        if !seen.insert(row.agent) {
            return Err(format!("Duplicate usage reserve for {}", row.agent.label()));
        }
        validate(row.session_min_left_pct, row.week_min_left_pct)?;
    }
    if let Set::To(profile) = &patch.fallback_profile {
        ensure_profile_exists(settings, profile)?;
    }
    for id in patch.fallback_profiles.iter().flatten() {
        ensure_profile_exists(settings, id)?;
    }
    let guard = &mut settings.governor.usage_guard;
    if let Some(rows) = patch.agents {
        guard.agents = rows
            .into_iter()
            .filter(|row| row.session_min_left_pct.is_some() || row.week_min_left_pct.is_some())
            .map(|row| AgentUsageGuard {
                agent: row.agent,
                session_min_left_pct: row.session_min_left_pct,
                week_min_left_pct: row.week_min_left_pct,
            })
            .collect();
    }
    if let Some(ids) = patch.fallback_profiles {
        guard.fallback_profiles = ids;
    }
    guard.enabled = patch.enabled.unwrap_or(guard.enabled);
    guard.session_min_left_pct = patch
        .session_min_left_pct
        .unwrap_or(guard.session_min_left_pct);
    guard.week_min_left_pct = patch.week_min_left_pct.unwrap_or(guard.week_min_left_pct);
    guard.action = patch.action.unwrap_or(guard.action);
    match patch.fallback_profile {
        Set::Keep => {}
        Set::Clear => guard.fallback_profile = None,
        Set::To(profile) => guard.fallback_profile = Some(profile),
    }
    Ok(())
}

fn ensure_profile_exists(settings: &Settings, id: &ProfileId) -> Result<(), String> {
    if tsumugi_core::profiles::startable(settings)
        .iter()
        .any(|p| &p.id == id)
    {
        Ok(())
    } else {
        Err(format!("profile `{id}` is not defined"))
    }
}

fn apply_suggestions(settings: &mut Settings, patch: MobileSuggestionsPatch) -> Result<(), String> {
    if let Some(enabled) = patch.enabled {
        settings.suggestions.enabled = enabled;
    }
    match patch.generator {
        Set::Keep => {}
        Set::Clear => settings.suggestions.generator = None,
        Set::To(target) => {
            if let Some(profile) = &target.profile {
                ensure_profile_exists(settings, profile)?;
            }
            settings.suggestions.generator = Some(Suggester {
                profile: target.profile,
                model: target.model.trim().to_string(),
            });
        }
    }
    Ok(())
}

fn apply_voice_input(settings: &mut Settings, patch: MobileVoiceInputPatch) -> Result<(), String> {
    match patch.refiner {
        Set::Keep => {}
        Set::Clear => settings.voice_input.refiner = None,
        Set::To(target) => {
            if let Some(profile) = &target.profile {
                ensure_profile_exists(settings, profile)?;
            }
            settings.voice_input.refiner = Some(Refiner {
                profile: target.profile,
                model: target.model.trim().to_string(),
            });
        }
    }
    Ok(())
}

/// Refuse `effort` for `model` of `profile` when the provider listed the
/// model and says it does not take it. What the provider has not said, a
/// profile it has not answered for or a model it does not list, is not refused.
fn refuse_unknown_effort(
    catalog: &[ProfileModels],
    profile: &ProfileId,
    model: &str,
    effort: &str,
) -> Result<(), String> {
    let known = catalog
        .iter()
        .find(|entry| &entry.profile == profile)
        .is_some_and(|entry| entry.models.is_some());
    if known && !effort_fits(catalog, profile, model, effort) {
        let model = if model.trim().is_empty() {
            "its default model"
        } else {
            model.trim()
        };
        return Err(format!(
            "profile `{profile}` does not take the effort `{}` for {model}",
            effort.trim()
        ));
    }
    Ok(())
}

fn apply_profile(
    settings: &mut Settings,
    catalog: &[ProfileModels],
    patch: MobileAgentProfilePatch,
) -> Result<(), String> {
    if let Some(name) = patch.name {
        tsumugi_core::profiles::rename_profile(settings, &patch.id, &name)?;
    }
    let profile = tsumugi_core::profiles::profile_mut(settings, &patch.id)?;
    if let Some(poll_usage) = patch.poll_usage {
        profile.poll_usage = poll_usage;
    }
    if let Some(usage_limits) = patch.usage_limits {
        profile.usage_limits = usage_limits;
    }
    let touches_options = patch.options.is_some() || patch.effort.is_some();
    if let Some(options) = patch.options {
        if options.agent() != profile.agent() {
            return Err(format!(
                "profile `{}` starts {}, not {}",
                patch.id,
                profile.agent().label(),
                options.agent().label()
            ));
        }
        let kept = profile.options.claude().map(|o| o.effort.clone());
        profile.options = validate_agent_options(options)?;
        // A phone before protocol 68 sends no effort, so saving its other
        // options leaves the one set on the work host; one that names it
        // apart from the options sets it, an empty one clearing it.
        if let (Some(kept), Some(now)) = (kept, profile.options.claude_mut())
            && patch.effort.is_none()
            && now.effort.is_empty()
        {
            now.effort = kept;
        }
    }
    if let Some(effort) = patch.effort {
        let effort = effort.trim().to_string();
        let claude = profile
            .options
            .claude_mut()
            .ok_or_else(|| format!("profile `{}` takes no Claude effort", patch.id))?;
        claude.effort = effort;
    }
    if touches_options && let Some(claude) = profile.options.claude() {
        refuse_unknown_effort(catalog, &patch.id, &claude.model, &claude.effort)?;
    }
    Ok(())
}

fn validate_agent_options(options: MobileAgentOptions) -> Result<AgentOptions, String> {
    match options {
        MobileAgentOptions::Claude(o) => {
            let mode = o.permission_mode.trim().to_string();
            if !matches!(
                mode.as_str(),
                "" | "default" | "acceptEdits" | "plan" | "bypassPermissions"
            ) {
                return Err(format!("invalid Claude permission mode `{mode}`"));
            }
            Ok(AgentOptions::Claude(SessionOptions {
                model: o.model.trim().to_string(),
                effort: o.effort.trim().to_string(),
                permission_mode: mode,
                disallowed_tools: clean_list(o.disallowed_tools),
                read_only: None,
                writable: Vec::new(),
                confirm_channel_warning: o.confirm_channel_warning,
            }))
        }
        MobileAgentOptions::Codex(o) => {
            let approval = o.approval_policy.trim().to_string();
            if !matches!(approval.as_str(), "" | "on-request" | "never") {
                return Err(format!("invalid Codex approval policy `{approval}`"));
            }
            let sandbox = o.sandbox_mode.trim().to_string();
            if !matches!(
                sandbox.as_str(),
                "" | "read-only" | "workspace-write" | "danger-full-access"
            ) {
                return Err(format!("invalid Codex sandbox mode `{sandbox}`"));
            }
            Ok(AgentOptions::Codex(CodexOptions {
                model: o.model.trim().to_string(),
                reasoning_effort: o.reasoning_effort.trim().to_string(),
                approval_policy: approval,
                sandbox_mode: sandbox,
            }))
        }
        MobileAgentOptions::Pi(o) => Ok(AgentOptions::Pi(PiOptions {
            model: o.model.trim().to_string(),
            thinking: o.thinking.trim().to_string(),
            tools: clean_list(o.tools),
        })),
        MobileAgentOptions::OpenCode(o) => {
            let mut permissions = Vec::with_capacity(o.permissions.len());
            for rule in o.permissions {
                let effect = rule.effect.trim().to_string();
                if !matches!(effect.as_str(), "allow" | "ask" | "deny") {
                    return Err(format!("invalid OpenCode rule effect `{effect}`"));
                }
                let action = rule.action.trim().to_string();
                if action.is_empty() {
                    return Err("OpenCode permission rule action cannot be empty".into());
                }
                let resource = match rule.resource.trim() {
                    "" => "*".to_string(),
                    other => other.to_string(),
                };
                permissions.push(OpenCodeRule {
                    action,
                    resource,
                    effect,
                });
            }
            Ok(AgentOptions::OpenCode(OpenCodeOptions {
                model: o.model.trim().to_string(),
                agent: o.agent.trim().to_string(),
                permissions,
                auto: o.auto,
            }))
        }
        MobileAgentOptions::Cursor(o) => {
            let sandbox = o.sandbox.trim().to_string();
            if !matches!(sandbox.as_str(), "" | "enabled" | "disabled") {
                return Err(format!("invalid Cursor sandbox `{sandbox}`"));
            }
            Ok(AgentOptions::Cursor(CursorOptions {
                model: o.model.trim().to_string(),
                mode: o.mode.trim().to_string(),
                sandbox,
            }))
        }
        MobileAgentOptions::Antigravity(o) => Ok(AgentOptions::Antigravity(AntigravityOptions {
            model: o.model.trim().to_string(),
            effort: o.effort.trim().to_string(),
            mode: o.mode.trim().to_string(),
            sandbox: o.sandbox,
        })),
        MobileAgentOptions::Generic(o) => Ok(AgentOptions::Generic(GenericOptions {
            prompt: o.prompt,
            prompt_flag: o.prompt_flag.trim().to_string(),
            model: String::new(),
        })),
    }
}

fn clean_list(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn apply_leader(
    settings: &mut Settings,
    catalog: &[ProfileModels],
    patch: MobileLeaderPatch,
) -> Result<(), String> {
    if let Some(language) = patch.language {
        settings.language = language.trim().to_string();
    }
    match patch.profile {
        Set::Keep => {}
        Set::Clear => settings.leader.profile = None,
        Set::To(id) => {
            ensure_profile_exists(settings, &id)?;
            settings.leader.profile = Some(id);
        }
    }
    if let Some(model) = patch.model {
        settings.leader.model = model.trim().to_string();
    }
    if let Some(max_workers) = patch.max_workers {
        if !(1..=32).contains(&max_workers) {
            return Err("Workers at once must be between 1 and 32".into());
        }
        settings.leader.max_workers = max_workers;
    }
    if let Some(ask_opener) = patch.ask_opener {
        settings.delegation.ask_opener = ask_opener;
    }
    let light = resolve_tier_patch(
        settings,
        catalog,
        settings.worker_tiers.light.as_ref(),
        patch.light,
        patch.light_fallbacks,
    )?;
    let standard = resolve_tier_patch(
        settings,
        catalog,
        settings.worker_tiers.standard.as_ref(),
        patch.standard,
        patch.standard_fallbacks,
    )?;
    let heavy = resolve_tier_patch(
        settings,
        catalog,
        settings.worker_tiers.heavy.as_ref(),
        patch.heavy,
        patch.heavy_fallbacks,
    )?;
    if let Some(val) = light {
        settings.worker_tiers.light = val;
    }
    if let Some(val) = standard {
        settings.worker_tiers.standard = val;
    }
    if let Some(val) = heavy {
        settings.worker_tiers.heavy = val;
    }
    if let Some(discretion) = patch.discretion {
        apply_discretion(&mut settings.leader.discretion, discretion);
    }
    Ok(())
}

fn resolve_tier_patch(
    settings: &Settings,
    catalog: &[ProfileModels],
    old: Option<&WorkerTier>,
    patch: Set<MobileModelTarget>,
    alternatives: Option<Vec<MobileModelTarget>>,
) -> Result<Option<Option<WorkerTier>>, String> {
    let mut tier = match patch {
        Set::Keep if alternatives.is_none() => return Ok(None),
        Set::Keep => old.cloned().unwrap_or_default(),
        Set::Clear => return Ok(Some(None)),
        Set::To(target) => {
            if let Some(profile) = &target.profile {
                ensure_profile_exists(settings, profile)?;
            }
            let model = target.model.trim().to_owned();
            let effort = target.effort.trim().to_owned();
            refuse_unknown_effort(
                catalog,
                target.profile.as_ref().unwrap_or(&settings.profile),
                &model,
                &effort,
            )?;
            WorkerTier {
                profile: target.profile,
                model,
                effort,
                fallbacks: old.map(|t| t.fallbacks.clone()).unwrap_or_default(),
            }
        }
    };
    if let Some(list) = alternatives {
        tier.fallbacks.clear();
        for target in list {
            let profile = target.profile.ok_or("Choose a fallback profile")?;
            ensure_profile_exists(settings, &profile)?;
            let model = target.model.trim().to_owned();
            let effort = target.effort.trim().to_owned();
            refuse_unknown_effort(catalog, &profile, &model, &effort)?;
            tier.fallbacks
                .push(tsumugi_core::settings::WorkerTierFallback {
                    profile,
                    model,
                    effort,
                });
        }
    }
    Ok(Some((tier != WorkerTier::default()).then_some(tier)))
}

fn apply_discretion(
    target: &mut tsumugi_core::settings::DiscretionSettings,
    patch: MobileDiscretionPatch,
) {
    let how = |on| {
        if on {
            Discretion::Decide
        } else {
            Discretion::Ask
        }
    };
    if let Some(on) = patch.manage_sessions {
        target.manage_sessions = how(on);
    }
    if let Some(on) = patch.merge_to_main {
        target.merge_to_main = how(on);
    }
    if let Some(on) = patch.merge_over_changes {
        target.merge_over_changes = how(on);
    }
    if let Some(on) = patch.remove_worktrees {
        target.remove_worktrees = how(on);
    }
    if let Some(on) = patch.close_issues {
        target.close_issues = how(on);
    }
    if let Some(on) = patch.push {
        target.push = how(on);
    }
    if let Some(on) = patch.force {
        target.force = how(on);
    }
    if let Some(on) = patch.delete_unmerged_branches {
        target.delete_unmerged_branches = how(on);
    }
    if let Some(on) = patch.research_issues {
        target.research_issues = how(on);
    }
    if let Some(on) = patch.design_choices {
        target.design_choices = how(on);
    }
}

fn apply_general(settings: &mut Settings, patch: MobileGeneralPatch) -> Result<(), String> {
    if let Some(keep_awake) = patch.keep_awake {
        settings.keep_awake = keep_awake;
    }
    if let Some(close) = patch.close_successful_commands {
        settings.close_successful_commands = close;
    }
    if let Some(scratch_dir) = patch.scratch_dir {
        settings.scratch_dir = scratch_dir.trim().to_string();
    }
    if let Some(rename_sessions) = patch.rename_sessions {
        settings.rename_sessions = rename_sessions;
    }
    if let Some(ghq) = patch.picker_ghq {
        settings.picker.ghq = ghq;
    }
    if let Some(roots) = patch.picker_roots {
        settings.picker.roots = clean_list(roots);
    }
    if let Some(n) = patch.log_commits {
        if !(1..=1000).contains(&n) {
            return Err("Changes in Log must be between 1 and 1000".into());
        }
        settings.details.log_commits = n as usize;
    }
    if let Some(n) = patch.diff_lines {
        if !(1..=100_000).contains(&n) {
            return Err("Lines of a diff must be between 1 and 100000".into());
        }
        settings.details.diff_lines = n as usize;
    }
    if let Some(n) = patch.links_shown {
        if !(1..=1000).contains(&n) {
            return Err("Links shown must be between 1 and 1000".into());
        }
        settings.details.links_shown = n as usize;
    }
    if let Some(n) = patch.links_kept {
        if !(1..=1000).contains(&n) {
            return Err("Links kept must be between 1 and 1000".into());
        }
        settings.details.links_kept = n as usize;
    }
    Ok(())
}

fn apply_programs(settings: &mut Settings, patch: MobileProgramsPatch) {
    if let Some(via_shell) = patch.neovim_via_shell {
        settings.neovim.via_shell = via_shell;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{Agent, ProviderModel};

    fn write_settings(path: &Path, settings: &Settings) {
        let text = toml::to_string_pretty(&settings.clone().sane()).unwrap();
        crate::config::write(path, &text).unwrap();
    }

    fn persist_to(path: &Path) -> impl FnOnce(Settings) -> Result<(), String> + '_ {
        move |next| {
            let text = toml::to_string_pretty(&next.sane()).map_err(|e| e.to_string())?;
            crate::config::write(path, &text).map_err(|e| e.to_string())
        }
    }

    #[test]
    fn reading_missing_settings_returns_defaults_and_omits_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let snap = snapshot_from(&crate::config::file(&path), &[]);
        assert_eq!(snap.revision, "missing");
        assert_eq!(snap.settings_error, None);
        assert!(snap.settings.suggestions.enabled);
        assert_eq!(snap.settings.suggestions.generator, None);
        assert_eq!(snap.settings.leader.max_workers, 2);
        assert!(!snap.settings.programs.shell_custom_command);
        assert_eq!(snap.settings.programs.shell_env_count, 0);
    }

    #[test]
    fn looking_for_lessons_is_told_and_turned_off_and_on() {
        let mut settings = Settings::default();
        let told = |settings: &Settings| curate(settings).lessons.unwrap().enabled;
        assert!(told(&settings));
        let patch = |enabled| MobileSettingsPatch {
            lessons: Some(MobileLessonsPatch { enabled }),
            ..Default::default()
        };
        apply_patch(&mut settings, &[], patch(Some(false))).unwrap();
        assert!(!told(&settings));
        apply_patch(&mut settings, &[], patch(None)).unwrap();
        assert!(!told(&settings));
        apply_patch(&mut settings, &[], patch(Some(true))).unwrap();
        assert!(told(&settings));
    }

    #[test]
    fn the_model_that_corrects_dictation_is_told_set_and_cleared() {
        let mut settings = Settings::default();
        let told = |settings: &Settings| curate(settings).voice_input.unwrap().refiner;
        assert_eq!(told(&settings), None);
        let patch = |refiner| MobileSettingsPatch {
            voice_input: Some(MobileVoiceInputPatch { refiner }),
            ..Default::default()
        };
        let target = |profile: &str| MobileModelTarget {
            profile: Some(profile.parse().unwrap()),
            model: "haiku".into(),
            effort: String::new(),
        };
        apply_patch(&mut settings, &[], patch(Set::To(target("claude")))).unwrap();
        assert_eq!(told(&settings), Some(target("claude")));
        assert!(apply_patch(&mut settings, &[], patch(Set::To(target("gone")))).is_err());
        assert_eq!(told(&settings), Some(target("claude")));
        apply_patch(&mut settings, &[], patch(Set::Clear)).unwrap();
        assert_eq!(told(&settings), None);
    }

    #[test]
    fn reading_settings_hides_raw_commands_env_vars_and_home_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut s = Settings::default();
        s.shell.command = vec!["/bin/zsh".into(), "-l".into()];
        s.shell
            .env
            .insert("API_SECRET".into(), "super-secret".into());
        s.neovim.command = vec!["nvim".into(), "-u".into(), "custom.lua".into()];
        s.neovim.via_shell = true;
        s.neovim.env.insert("NVIM_TOKEN".into(), "hidden".into());
        s.profiles[0].home = Some("/Users/me/.local/share/tsumugi/profiles/work".into());
        s.profiles[0].launch.command = vec!["claude".into(), "--flag".into()];
        s.profiles[0]
            .launch
            .env
            .insert("ANTHROPIC_API_KEY".into(), "sk-secret".into());
        write_settings(&path, &s);

        let catalog = vec![ProfileModels {
            profile: s.profiles[0].id.clone(),
            agent: Agent::Claude,
            home: s.profiles[0].home.clone(),
            default: true,
            models: Some(vec![ProviderModel {
                id: "haiku".into(),
                name: "Claude Haiku".into(),
                description: String::new(),
                resolved: None,
                ..Default::default()
            }]),
        }];
        let snap = snapshot_from(&crate::config::file(&path), &catalog);
        let serialized = serde_json::to_string(&snap).unwrap();
        for secret in [
            "API_SECRET",
            "super-secret",
            "NVIM_TOKEN",
            "hidden",
            "ANTHROPIC_API_KEY",
            "sk-secret",
            "/Users/me/.local/share/tsumugi/profiles/work",
            "/bin/zsh",
            "custom.lua",
            "--flag",
        ] {
            assert!(
                !serialized.contains(secret),
                "snapshot leaked {secret}: {serialized}"
            );
        }
        assert!(snap.settings.profiles[0].own_login);
        assert!(snap.settings.programs.shell_custom_command);
        assert_eq!(snap.settings.programs.shell_env_count, 1);
        assert!(snap.settings.programs.neovim_custom_command);
        assert!(snap.settings.programs.neovim_via_shell);
        assert_eq!(snap.settings.programs.neovim_env_count, 1);
        assert_eq!(snap.profile_models[0].models[0].id, "haiku");
    }

    #[test]
    fn agent_reserves_replace_atomically_and_survive_older_phones() {
        let mut settings = Settings::default();
        let read = |s: &Settings| curate(s).usage_guard.unwrap();
        let patch = |agents, enabled| MobileSettingsPatch {
            usage_guard: Some(MobileUsageGuardPatch {
                agents,
                enabled: Some(enabled),
                ..Default::default()
            }),
            ..Default::default()
        };
        let codex = MobileAgentUsageGuard {
            agent: Agent::Codex,
            session_min_left_pct: Some(0),
            week_min_left_pct: None,
        };
        let empty = MobileAgentUsageGuard {
            agent: Agent::Claude,
            session_min_left_pct: None,
            week_min_left_pct: None,
        };
        assert_eq!(read(&settings).agents, Some(vec![]));
        let reserve = |session| AgentUsageGuard {
            agent: Agent::Codex,
            session_min_left_pct: Some(session),
            week_min_left_pct: None,
        };
        settings.governor.usage_guard.agents = vec![reserve(20), reserve(0)];
        assert_eq!(read(&settings).agents, Some(vec![codex.clone()]));
        apply_patch(
            &mut settings,
            &[],
            patch(Some(vec![codex.clone(), empty.clone()]), true),
        )
        .unwrap();
        apply_patch(&mut settings, &[], patch(None, false)).unwrap();
        let saved = read(&settings);
        assert_eq!(saved.agents, Some(vec![codex.clone()]));
        for invalid in [
            codex.clone(),
            MobileAgentUsageGuard {
                week_min_left_pct: Some(101),
                ..empty
            },
        ] {
            assert!(
                apply_patch(
                    &mut settings,
                    &[],
                    patch(Some(vec![codex.clone(), invalid]), true)
                )
                .is_err()
            );
            assert_eq!(read(&settings), saved);
        }
        apply_patch(&mut settings, &[], patch(Some(vec![]), true)).unwrap();
        assert_eq!(read(&settings).agents, Some(vec![]));
    }

    #[test]
    fn the_usage_guard_is_read_and_patched_by_what_changed() {
        let mut settings = Settings::default();
        let guard = |settings: &Settings| curate(settings).usage_guard.unwrap();
        assert!(guard(&settings).enabled);
        let patch = |usage_guard| MobileSettingsPatch {
            usage_guard: Some(usage_guard),
            ..Default::default()
        };
        apply_patch(
            &mut settings,
            &[],
            patch(MobileUsageGuardPatch {
                session_min_left_pct: Some(35),
                action: Some(tsumugi_model::usage::GuardAction::Fallback),
                fallback_profile: Set::To("codex".parse().unwrap()),
                ..Default::default()
            }),
        )
        .unwrap();
        let read = guard(&settings);
        assert_eq!(
            (read.session_min_left_pct, read.week_min_left_pct),
            (35, 10)
        );
        assert_eq!(read.action, tsumugi_model::usage::GuardAction::Fallback);
        assert_eq!(read.fallback_profile, Some("codex".parse().unwrap()));
        for wrong in [
            MobileUsageGuardPatch {
                week_min_left_pct: Some(101),
                ..Default::default()
            },
            MobileUsageGuardPatch {
                fallback_profile: Set::To("gone".parse().unwrap()),
                ..Default::default()
            },
        ] {
            assert!(apply_patch(&mut settings, &[], patch(wrong)).is_err());
        }
        assert_eq!(guard(&settings), read);
    }

    #[test]
    fn patching_applies_only_changed_fields_and_preserves_hidden_and_pc_only_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut initial = Settings {
            zoom: 1.5,
            font_family: "My Font".into(),
            ..Settings::default()
        };
        initial.shell.command = vec!["/usr/bin/fish".into()];
        initial.shell.env.insert("SECRET".into(), "keep-me".into());
        initial.neovim.command = vec!["nvim".into(), "--clean".into()];
        initial.neovim.env.insert("NVIM_ENV".into(), "keep".into());
        initial.profiles[0].home = Some("/var/tsumugi/profiles/p1".into());
        initial.profiles[0].launch.command = vec!["/opt/claude".into()];
        initial.profiles[0]
            .launch
            .env
            .insert("TOKEN".into(), "keep-token".into());
        initial.delegation.worker_max_turns = Some(42);
        initial.details.capture_delay_seconds = 17;
        write_settings(&path, &initial);

        let before = snapshot_from(&crate::config::file(&path), &[]);
        let patch = MobileSettingsPatch {
            suggestions: Some(MobileSuggestionsPatch {
                enabled: Some(false),
                generator: Set::To(MobileModelTarget {
                    profile: Some("claude".parse().unwrap()),
                    model: "haiku".into(),
                    effort: String::new(),
                }),
            }),
            default_profile: Some("codex".parse().unwrap()),
            leader: Some(MobileLeaderPatch {
                max_workers: Some(5),
                language: Some("ja".into()),
                ask_opener: Some(false),
                light: Set::To(MobileModelTarget {
                    profile: Some("claude".parse().unwrap()),
                    model: "haiku".into(),
                    effort: String::new(),
                }),
                discretion: Some(MobileDiscretionPatch {
                    push: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            general: Some(MobileGeneralPatch {
                rename_sessions: Some(false),
                scratch_dir: Some("~/work/scratch".into()),
                ..Default::default()
            }),
            programs: Some(MobileProgramsPatch {
                neovim_via_shell: Some(true),
            }),
            ..Default::default()
        };

        let answer = patch_at(
            &path,
            &[],
            before.revision.clone(),
            patch,
            persist_to(&path),
        )
        .unwrap();
        let Answer::MobileSettingsSaved(saved) = answer else {
            panic!("expected MobileSettingsSaved, got {answer:?}");
        };
        assert_ne!(saved.revision, before.revision);

        let reread = settings::read(&crate::config::file(&path)).unwrap();
        // Patched fields applied
        assert!(!reread.suggestions.enabled);
        assert_eq!(
            reread.suggestions.generator.as_ref().unwrap().model,
            "haiku"
        );
        assert_eq!(reread.profile.as_str(), "codex");
        assert_eq!(reread.leader.max_workers, 5);
        assert_eq!(reread.language, "ja");
        assert!(!reread.delegation.ask_opener);
        assert_eq!(reread.worker_tiers.light.as_ref().unwrap().model, "haiku");
        assert_eq!(reread.leader.discretion.push, Discretion::Decide);
        assert_eq!(reread.leader.discretion.force, Discretion::Ask);
        assert!(!reread.rename_sessions);
        assert_eq!(reread.scratch_dir, "~/work/scratch");
        assert!(reread.neovim.via_shell);

        // Hidden, secret, and PC-only fields preserved verbatim
        assert_eq!(reread.zoom, 1.5);
        assert_eq!(reread.font_family, "My Font");
        assert_eq!(reread.shell.command, vec!["/usr/bin/fish"]);
        assert_eq!(
            reread.shell.env.get("SECRET").map(String::as_str),
            Some("keep-me")
        );
        assert_eq!(reread.neovim.command, vec!["nvim", "--clean"]);
        assert_eq!(
            reread.neovim.env.get("NVIM_ENV").map(String::as_str),
            Some("keep")
        );
        assert_eq!(
            reread.profiles[0].home.as_deref(),
            Some(Path::new("/var/tsumugi/profiles/p1"))
        );
        assert_eq!(reread.profiles[0].launch.command, vec!["/opt/claude"]);
        assert_eq!(
            reread.profiles[0]
                .launch
                .env
                .get("TOKEN")
                .map(String::as_str),
            Some("keep-token")
        );
        assert_eq!(reread.delegation.worker_max_turns, Some(42));
        assert_eq!(reread.details.capture_delay_seconds, 17);
    }

    #[test]
    fn concurrent_pc_edit_causes_conflict_and_preserves_pc_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let initial = Settings::default();
        write_settings(&path, &initial);
        let snap = snapshot_from(&crate::config::file(&path), &[]);

        // PC concurrently edits settings.toml
        let mut pc_edited = initial.clone();
        pc_edited.leader.max_workers = 8;
        write_settings(&path, &pc_edited);

        // Android saves with stale revision
        let patch = MobileSettingsPatch {
            leader: Some(MobileLeaderPatch {
                max_workers: Some(4),
                ..Default::default()
            }),
            ..Default::default()
        };
        let answer = patch_at(&path, &[], snap.revision, patch, persist_to(&path)).unwrap();
        let Answer::MobileSettingsConflict { current, .. } = answer else {
            panic!("expected conflict, got {answer:?}");
        };
        assert_eq!(current.settings.leader.max_workers, 8);
        assert_eq!(
            settings::read(&crate::config::file(&path))
                .unwrap()
                .leader
                .max_workers,
            8
        );
    }

    #[test]
    fn invalid_settings_file_reports_error_and_refuses_patch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let broken = "unknown_key = true\n";
        std::fs::write(&path, broken).unwrap();

        let snap = snapshot_from(&crate::config::file(&path), &[]);
        assert!(snap.settings_error.is_some());

        let err = patch_at(
            &path,
            &[],
            snap.revision,
            MobileSettingsPatch {
                general: Some(MobileGeneralPatch {
                    rename_sessions: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            },
            persist_to(&path),
        )
        .unwrap_err();
        assert!(err.contains("Fix the configuration file"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn invalid_patch_values_are_rejected_without_touching_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        write_settings(&path, &Settings::default());
        let before_text = std::fs::read_to_string(&path).unwrap();
        let rev = snapshot_from(&crate::config::file(&path), &[]).revision;

        let invalid_patches = vec![
            MobileSettingsPatch {
                leader: Some(MobileLeaderPatch {
                    max_workers: Some(0),
                    ..Default::default()
                }),
                ..Default::default()
            },
            MobileSettingsPatch {
                leader: Some(MobileLeaderPatch {
                    max_workers: Some(33),
                    ..Default::default()
                }),
                ..Default::default()
            },
            MobileSettingsPatch {
                default_profile: Some("missing-profile".parse().unwrap()),
                ..Default::default()
            },
            MobileSettingsPatch {
                profiles: vec![MobileAgentProfilePatch {
                    id: "claude".parse().unwrap(),
                    name: Some("   ".into()),
                    poll_usage: None,
                    usage_limits: None,
                    options: None,
                    effort: None,
                }],
                ..Default::default()
            },
            MobileSettingsPatch {
                profiles: vec![MobileAgentProfilePatch {
                    id: "claude".parse().unwrap(),
                    name: None,
                    poll_usage: None,
                    usage_limits: None,
                    options: Some(MobileAgentOptions::Codex(CodexOptions::default())),
                    effort: None,
                }],
                ..Default::default()
            },
            MobileSettingsPatch {
                profiles: vec![MobileAgentProfilePatch {
                    id: "claude".parse().unwrap(),
                    name: None,
                    poll_usage: None,
                    usage_limits: None,
                    options: Some(MobileAgentOptions::Claude(SessionOptions {
                        permission_mode: "bogus".into(),
                        ..Default::default()
                    })),
                    effort: None,
                }],
                ..Default::default()
            },
            MobileSettingsPatch {
                general: Some(MobileGeneralPatch {
                    log_commits: Some(0),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];

        for patch in invalid_patches {
            assert!(patch_at(&path, &[], rev.clone(), patch, persist_to(&path)).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before_text);
        }
    }

    #[test]
    fn saving_a_claude_profile_from_the_phone_keeps_its_effort() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut s = Settings::default();
        tsumugi_core::profiles::profile_mut(&mut s, &"claude".parse().unwrap())
            .unwrap()
            .options
            .claude_mut()
            .unwrap()
            .effort = "max".into();
        write_settings(&path, &s);
        let rev = snapshot_from(&crate::config::file(&path), &[]).revision;

        let patch = MobileSettingsPatch {
            profiles: vec![MobileAgentProfilePatch {
                id: "claude".parse().unwrap(),
                name: None,
                poll_usage: None,
                usage_limits: None,
                options: Some(MobileAgentOptions::Claude(SessionOptions {
                    model: "opus".into(),
                    ..Default::default()
                })),
                effort: None,
            }],
            ..Default::default()
        };
        patch_at(&path, &[], rev, patch, persist_to(&path)).unwrap();

        let saved = settings::read(&crate::config::file(&path)).unwrap();
        let claude = saved
            .profiles
            .iter()
            .find(|p| p.id.as_str() == "claude")
            .and_then(|p| p.options.claude().cloned())
            .unwrap();
        assert_eq!(
            (claude.model.as_str(), claude.effort.as_str()),
            ("opus", "max")
        );
    }

    #[test]
    fn editing_a_tier_from_an_older_phone_preserves_its_alternatives() {
        let mut settings = Settings::default();
        let choice = MobileModelTarget {
            profile: Some("claude".parse().unwrap()),
            model: "opus".into(),
            effort: "high".into(),
        };
        apply_leader(
            &mut settings,
            &effort_catalog(),
            MobileLeaderPatch {
                light_fallbacks: Some(vec![choice.clone()]),
                ..Default::default()
            },
        )
        .unwrap();
        apply_leader(
            &mut settings,
            &[],
            MobileLeaderPatch {
                light: Set::To(MobileModelTarget {
                    model: "haiku".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            curate(&settings).leader.tiers.light_fallbacks,
            Some(vec![choice])
        );
        apply_leader(
            &mut settings,
            &[],
            MobileLeaderPatch {
                light_fallbacks: Some(vec![]),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(settings.worker_tiers.light.unwrap().fallbacks.is_empty());
    }

    #[test]
    fn emptying_a_worker_tier_removes_its_definition() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut s = Settings::default();
        s.worker_tiers.light = Some(WorkerTier {
            fallbacks: Vec::new(),
            profile: Some("claude".parse().unwrap()),
            model: "haiku".into(),
            effort: String::new(),
        });
        write_settings(&path, &s);
        let rev = snapshot_from(&crate::config::file(&path), &[]).revision;

        let patch = MobileSettingsPatch {
            leader: Some(MobileLeaderPatch {
                light: Set::To(MobileModelTarget {
                    profile: None,
                    model: "   ".into(),
                    effort: String::new(),
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        patch_at(&path, &[], rev, patch, persist_to(&path)).unwrap();
        let reread = settings::read(&crate::config::file(&path)).unwrap();
        assert_eq!(reread.worker_tiers.light, None);
    }

    /// A catalog whose Claude profile lists `opus` taking `low`/`high` and
    /// `haiku` taking no effort.
    fn effort_catalog() -> Vec<ProfileModels> {
        let model = |id: &str, efforts: &[&str]| ProviderModel {
            id: id.into(),
            name: id.into(),
            description: format!("the {id}"),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            default_effort: efforts.first().map(|e| e.to_string()),
            ..Default::default()
        };
        vec![ProfileModels {
            profile: "claude".parse().unwrap(),
            agent: Agent::Claude,
            home: None,
            default: true,
            models: Some(vec![model("opus", &["low", "high"]), model("haiku", &[])]),
        }]
    }

    fn tier_patch(model: &str, effort: &str) -> MobileSettingsPatch {
        MobileSettingsPatch {
            leader: Some(MobileLeaderPatch {
                heavy: Set::To(MobileModelTarget {
                    profile: Some("claude".parse().unwrap()),
                    model: model.into(),
                    effort: effort.into(),
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_worker_tier_s_effort_is_shown_saved_and_refused_for_a_model_that_does_not_take_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        write_settings(&path, &Settings::default());
        let catalog = effort_catalog();
        let rev = snapshot_from(&crate::config::file(&path), &catalog).revision;

        let saved = patch_at(
            &path,
            &catalog,
            rev.clone(),
            tier_patch("opus", " high "),
            persist_to(&path),
        )
        .unwrap();
        let Answer::MobileSettingsSaved(saved) = saved else {
            panic!("expected MobileSettingsSaved, got {saved:?}");
        };
        let tier = saved.settings.leader.tiers.heavy.unwrap();
        assert_eq!(
            (tier.model.as_str(), tier.effort.as_str()),
            ("opus", "high")
        );
        let listed = &saved.profile_models[0];
        assert_eq!(listed.models[0].efforts, ["low", "high"]);
        assert_eq!(listed.models[0].default_effort.as_deref(), Some("low"));
        assert_eq!(listed.models[0].description, "the opus");
        assert_eq!(listed.agent_efforts, agent_efforts(Agent::Claude));

        let before = std::fs::read_to_string(&path).unwrap();
        for (model, effort) in [("opus", "max"), ("haiku", "low")] {
            let rev = snapshot_from(&crate::config::file(&path), &catalog).revision;
            let error = patch_at(
                &path,
                &catalog,
                rev,
                tier_patch(model, effort),
                persist_to(&path),
            )
            .unwrap_err();
            assert!(error.contains("does not take the effort"), "{error}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
        // Nothing the provider has not said is refused.
        patch_at(
            &path,
            &[],
            snapshot_from(&crate::config::file(&path), &[]).revision,
            tier_patch("opus", "max"),
            persist_to(&path),
        )
        .unwrap();
    }

    fn claude_effort_patch(
        options: Option<SessionOptions>,
        effort: Option<&str>,
    ) -> MobileSettingsPatch {
        MobileSettingsPatch {
            profiles: vec![MobileAgentProfilePatch {
                id: "claude".parse().unwrap(),
                name: None,
                poll_usage: None,
                usage_limits: None,
                options: options.map(MobileAgentOptions::Claude),
                effort: effort.map(str::to_string),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_claude_profile_s_effort_from_the_phone_is_set_cleared_and_refused_when_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        write_settings(&path, &Settings::default());
        let catalog = effort_catalog();
        let opus = || SessionOptions {
            model: "opus".into(),
            ..Default::default()
        };
        let effort_now = || {
            let saved = settings::read(&crate::config::file(&path)).unwrap();
            saved
                .profile_of(Agent::Claude)
                .options
                .claude()
                .unwrap()
                .effort
                .clone()
        };
        let save = |patch| {
            let rev = snapshot_from(&crate::config::file(&path), &catalog).revision;
            patch_at(&path, &catalog, rev, patch, persist_to(&path))
        };

        save(claude_effort_patch(Some(opus()), Some("high"))).unwrap();
        assert_eq!(effort_now(), "high");
        // A patch that names none keeps it, as a phone before 68 sends.
        save(claude_effort_patch(Some(opus()), None)).unwrap();
        assert_eq!(effort_now(), "high");
        // An empty one clears it.
        save(claude_effort_patch(Some(opus()), Some(""))).unwrap();
        assert_eq!(effort_now(), "");
        let error = save(claude_effort_patch(Some(opus()), Some("max"))).unwrap_err();
        assert!(error.contains("does not take the effort"), "{error}");
        assert_eq!(effort_now(), "");
    }
}
