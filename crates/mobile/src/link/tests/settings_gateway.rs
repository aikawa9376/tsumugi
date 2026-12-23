use super::images::through_gateway_reads_at;
use super::*;
use crate::settings::{MachineSettingsOutcome, MachineSettingsSnapshot};
use tsumugi_model::Agent;
use tsumugi_model::config::SessionOptions;
use tsumugi_model::usage::ShownLimits;
use tsumugi_protocol::{
    CATCH_UP, MOBILE_EFFORT, MOBILE_SETTINGS, MobileAgentOptions, MobileAgentProfile,
    MobileDiscretionSettings, MobileGeneralSettings, MobileLeaderSettings, MobileMachineSettings,
    MobileProgramsSettings, MobileSettingsPatch, MobileSettingsSnapshot, MobileSuggestionsPatch,
    MobileSuggestionsSettings, MobileWorkerTiers, TASK_OVERLAPS,
};

fn sample_snapshot(rev: &str) -> MobileSettingsSnapshot {
    MobileSettingsSnapshot {
        revision: rev.into(),
        settings_error: None,
        settings: MobileMachineSettings {
            suggestions: MobileSuggestionsSettings {
                enabled: true,
                generator: None,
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
                language: String::new(),
                profile: None,
                model: String::new(),
                max_workers: 2,
                ask_opener: true,
                tiers: MobileWorkerTiers::default(),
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
                picker_roots: Vec::new(),
                log_commits: 50,
                diff_lines: 2000,
                links_shown: 5,
                links_kept: 100,
            },
            programs: MobileProgramsSettings {
                shell_custom_command: false,
                shell_env_count: 0,
                neovim_custom_command: false,
                neovim_via_shell: false,
                neovim_env_count: 0,
            },
            usage_guard: None,
            voice_input: None,
            lessons: None,
        },
        profile_models: Vec::new(),
    }
}

#[test]
fn mobile_settings_checks_exact_version_55_advertisement() {
    let mut hello = Hello {
        speaks: vec![CATCH_UP, TASK_OVERLAPS],
        build: "old".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    };
    assert!(!settings::supported(&hello, TASK_OVERLAPS));
    hello.speaks.push(MOBILE_SETTINGS);
    assert!(!settings::supported(&hello, CATCH_UP));
    assert!(settings::supported(&hello, MOBILE_SETTINGS));
    assert!(settings::supported(&hello, TASK_OVERLAPS));
}

#[tokio::test]
async fn an_older_host_without_version_55_is_never_asked_to_read_or_patch_settings() {
    let read = through_gateway_reads_at(CATCH_UP, Vec::new(), |remote, identity| async move {
        settings::read(&remote, &identity).await
    })
    .await;
    assert_eq!(read, Ok(None));

    let patch = through_gateway_reads_at(CATCH_UP, Vec::new(), |remote, identity| async move {
        settings::patch(
            &remote,
            &identity,
            "missing".into(),
            MobileSettingsPatch::default(),
            || true,
        )
        .await
    })
    .await;
    assert_eq!(patch, MachineSettingsOutcome::Unsupported);
}

#[tokio::test]
async fn the_phone_reads_and_patches_work_machine_settings_with_conflict_handling() {
    let snap = sample_snapshot("sha256:one");
    let read = through_gateway_reads_at(
        MOBILE_SETTINGS,
        vec![(
            Ask::ReadMobileSettings,
            Answer::MobileSettings(Box::new(snap.clone())),
        )],
        |remote, identity| async move { settings::read(&remote, &identity).await },
    )
    .await;
    assert_eq!(
        read,
        Ok(Some(MachineSettingsSnapshot::of(snap.clone(), false)))
    );

    let patch_body = MobileSettingsPatch {
        suggestions: Some(MobileSuggestionsPatch {
            enabled: Some(false),
            ..Default::default()
        }),
        ..Default::default()
    };
    let updated = sample_snapshot("sha256:two");
    let conflict = through_gateway_asks_at(
        MOBILE_SETTINGS,
        vec![(
            Ask::PatchMobileSettings {
                expected_revision: "sha256:one".into(),
                patch: Box::new(patch_body.clone()),
            },
            Answer::MobileSettingsConflict {
                message: "Settings changed elsewhere; reload before saving".into(),
                current: Box::new(updated.clone()),
            },
        )],
        |remote, identity| async move {
            settings::patch(&remote, &identity, "sha256:one".into(), patch_body, || true).await
        },
    )
    .await;
    assert_eq!(
        conflict,
        MachineSettingsOutcome::Conflict {
            why: "Settings changed elsewhere; reload before saving".into(),
            current: MachineSettingsSnapshot::of(updated, false),
        }
    );
}

#[tokio::test]
async fn only_a_host_that_advertised_version_68_makes_the_snapshot_editable_for_efforts() {
    let snap = sample_snapshot("sha256:one");
    for (version, editable) in [(MOBILE_SETTINGS, false), (MOBILE_EFFORT, true)] {
        let read = through_gateway_reads_at(
            version,
            vec![(
                Ask::ReadMobileSettings,
                Answer::MobileSettings(Box::new(snap.clone())),
            )],
            |remote, identity| async move { settings::read(&remote, &identity).await },
        )
        .await;
        let read = read.unwrap().unwrap();
        assert_eq!(read.effort_editable, editable, "{version:?}");
    }
}

async fn through_gateway_asks_at<F, Fut, T>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> T
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    super::images::through_gateway_mutations_at(version, expected_asks, act).await
}
