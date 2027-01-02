use super::*;
use std::collections::BTreeMap;

/// `settings` as tsumugi writes them, read back.
pub(crate) fn written_and_read(settings: &Settings) -> Settings {
    Settings::parse(&toml::to_string_pretty(settings).unwrap()).unwrap()
}

#[test]
fn retired_terminal_display_settings_do_not_break_files_or_recorded_session_launches() {
    let settings = Settings::parse(
        "[console]\ndisplay = \"kitty\"\nexternal_command = [\"kitty\"]\ncursor_blink = true\n",
    )
    .unwrap();
    assert!(settings.console.cursor_blink);
    let mut launch = serde_json::to_value(&settings).unwrap();
    launch["console"]["display"] = "custom".into();
    launch["console"]["external_command"] = serde_json::json!(["kitty"]);
    assert_eq!(
        serde_json::from_value::<Settings>(launch).unwrap(),
        settings
    );
    assert!(Settings::parse("[console]\nnonsense = true\n").is_err());
}

#[test]
fn retired_renderers_are_ignored_without_losing_the_other_settings() {
    for renderer in ["builtin", "kitty", "vte"] {
        for engine in ["auto", "cef", "webkit"] {
            let chosen = Settings::parse(&format!(
                "[console]\nrenderer = '{renderer}'\ncursor_blink = true\n[browser]\nengine = '{engine}'\nopen_links_in_app = true\n"
            )).unwrap();
            assert!(chosen.console.cursor_blink);
            assert!(chosen.browser.open_links_in_app);
            assert_eq!(written_and_read(&chosen), chosen);
            let mut launch = serde_json::to_value(&chosen).unwrap();
            assert!(launch["console"].get("renderer").is_none());
            assert!(launch["browser"].get("engine").is_none());
            launch["console"]["renderer"] = renderer.into();
            launch["browser"]["engine"] = engine.into();
            assert_eq!(serde_json::from_value::<Settings>(launch).unwrap(), chosen);
        }
    }
    assert!(Settings::parse("[browser]\nnonsense = true").is_err());
}

#[test]
fn successful_commands_close_by_default_and_the_choice_survives_saving() {
    let defaults = toml::Value::try_from(Settings::parse("").unwrap()).unwrap();
    assert_eq!(
        defaults.get("close_successful_commands"),
        Some(&true.into())
    );
    for on in [false, true] {
        let chosen = Settings::parse(&format!("close_successful_commands = {on}\n")).unwrap();
        let saved = toml::Value::try_from(written_and_read(&chosen)).unwrap();
        assert_eq!(saved.get("close_successful_commands"), Some(&on.into()));
    }
}

#[test]
fn the_console_and_prompt_default_to_fifteen_without_overriding_a_chosen_size() {
    assert_eq!(Settings::default().font_size, 15.0);
    assert_eq!(Settings::parse("").unwrap().font_size, 15.0);
    for size in [8.0, 13.0, 15.5, 32.0] {
        let chosen = Settings::parse(&format!("font_size = {size}\n")).unwrap();
        assert_eq!(chosen.font_size, size);
        assert_eq!(written_and_read(&chosen).font_size, size);
    }
}

#[test]
fn a_file_missing_reads_as_designed_and_one_that_cannot_be_had_names_itself() {
    use tsumugi_protocol::{ConfigFile, FileText};
    let file = |text| ConfigFile {
        path: "/c/settings.toml".into(),
        text,
    };
    assert_eq!(
        Settings::read(&file(FileText::Missing)),
        Ok(Settings::default())
    );
    let read = Settings::read(&file(FileText::Read {
        text: "zoom = 1.25\n".into(),
    }));
    assert_eq!(read.map(|s| s.zoom), Ok(1.25));
    let broken = Settings::read(&file(FileText::Read {
        text: "zoom = ".into(),
    }))
    .unwrap_err();
    assert!(
        broken.starts_with("Cannot load /c/settings.toml: "),
        "{broken}"
    );
    assert_eq!(
        Settings::read(&file(FileText::Unreadable {
            error: "denied".into()
        })),
        Err("Cannot read /c/settings.toml: denied".into())
    );
}

#[test]
fn each_agent_s_profile_is_edited_as_its_default_profile() {
    let mut s = Settings::parse("[codex]\ncommand = [\"/opt/codex\"]\n").unwrap();
    assert_eq!(s.profile_of(Agent::Codex).launch.command, ["/opt/codex"]);
    assert_eq!(s.profile_of(Agent::Claude).launch, Launch::default());
    s.profile_of_mut(Agent::Claude).launch.via_shell = true;
    assert!(s.profiles[0].launch.via_shell);
}

#[test]
fn a_file_written_before_sessions_could_start_sessions_still_loads_and_loses_that_section() {
    let settings =
        Settings::parse("[orchestration]\nmax_workers = 2\nmax_workers_per_run = 1\n").unwrap();
    assert_eq!(settings.delegation, DelegationSettings::default());
    let written = toml::to_string_pretty(&settings).unwrap();
    assert!(!written.contains("orchestration"), "{written}");
}

#[test]
fn sessions_open_sessions_unless_the_file_switches_it_off() {
    assert!(Settings::default().delegation.enabled);
    let off = Settings::parse("[delegation]\nenabled = false\n").unwrap();
    assert!(!off.delegation.enabled);
    assert!(off.delegation.ask_opener);
}

#[test]
fn supervised_sessions_consult_their_opener_unless_the_file_switches_it_off() {
    assert!(Settings::default().delegation.ask_opener);
    let off = Settings::parse("[delegation]\nask_opener = false\n").unwrap();
    assert!(off.delegation.enabled);
    assert!(!off.delegation.ask_opener);
}

#[test]
fn a_file_that_capped_sessions_opened_by_sessions_still_loads_and_loses_the_cap() {
    for cap in [0, 20] {
        let settings = Settings::parse(&format!("[delegation]\nmax_started = {cap}\n")).unwrap();
        assert_eq!(settings.delegation, DelegationSettings::default());
        let written = toml::to_string_pretty(&settings).unwrap();
        assert!(!written.contains("max_started"), "{written}");
    }
}

#[test]
fn machine_usage_is_enabled_by_default_and_each_resource_can_be_hidden() {
    let defaults = Settings::parse("").unwrap().usage;
    assert!(defaults.cpu && defaults.gpu && defaults.memory && defaults.storage);
    let settings =
        Settings::parse("[usage]\ncpu = false\ngpu = false\nmemory = true\nstorage = false\n")
            .unwrap();
    assert!(!settings.usage.cpu && !settings.usage.gpu && !settings.usage.storage);
    assert!(settings.usage.memory);
    assert_eq!(written_and_read(&settings), settings);
    assert!(Settings::parse("[usage]\nmemroy = false\n").is_err());
}

#[test]
fn confirming_tsumugi_s_channel_warning_is_on_unless_the_user_turns_it_off() {
    let claude = |s: &Settings| s.profile_of(Agent::Claude).claude().cloned().unwrap();
    assert!(claude(&Settings::parse("").unwrap()).confirm_channel_warning);
    let settings = Settings::parse("[sessions]\nconfirm_channel_warning = false\n").unwrap();
    assert!(!claude(&settings).confirm_channel_warning);
    assert_eq!(written_and_read(&settings), settings);
}

#[test]
fn a_file_written_before_profiles_that_chose_codex_starts_from_the_codex_profile() {
    assert_eq!(Settings::parse("").unwrap().default_agent(), Agent::Claude);
    let s = Settings::parse(
        r#"agent = "codex"
[codex]
command = ["/opt/bin/codex"]
via_shell = true
[codex.env]
FOO = "bar"
[codex_sessions]
model = "chosen-model"
"#,
    )
    .unwrap();
    assert_eq!(s.profile.as_str(), "codex");
    assert_eq!(s.default_agent(), Agent::Codex);
    let codex = s.profile_of(Agent::Codex);
    assert_eq!(codex.id.as_str(), "codex");
    assert_eq!(codex.home, None);
    assert_eq!(codex.launch.command, ["/opt/bin/codex"]);
    assert!(codex.launch.via_shell);
    assert_eq!(codex.launch.env.get("FOO").map(String::as_str), Some("bar"));
    assert_eq!(codex.codex().unwrap().model, "chosen-model");
    assert_eq!(
        s.profile_of(Agent::Claude).into_owned(),
        AgentProfile::builtin(Agent::Claude)
    );
    assert_eq!(written_and_read(&s), s);
    assert!(Settings::parse(r#"agent = "other""#).is_err());
}

#[test]
fn settings_not_named_are_as_designed() {
    let s = Settings::parse("zoom = 1.25\n").unwrap();
    assert_eq!(s.zoom, 1.25);
    assert_eq!(s.prompt_min_rows, 3);
    assert!(Settings::parse("colour = \"red\"\n").is_err());
}

#[test]
fn agents_name_their_sessions_unless_the_setting_says_not() {
    assert!(Settings::parse("").unwrap().rename_sessions);
    assert!(
        !Settings::parse("rename_sessions = false\n")
            .unwrap()
            .rename_sessions
    );
}

#[test]
fn the_mac_is_kept_awake_unless_the_setting_says_not() {
    assert!(Settings::parse("").unwrap().keep_awake);
    assert!(!Settings::parse("keep_awake = false\n").unwrap().keep_awake);
}

#[test]
fn settings_earlier_versions_kept_for_projects_are_read_and_dropped() {
    let s =
        Settings::parse("zoom = 1.25\nnaming_model = \"haiku\"\nprojects_dir = \"~/Projects\"\n")
            .unwrap();
    assert_eq!(s.zoom, 1.25);
}

#[test]
fn settings_out_of_reason_are_brought_in() {
    let s = Settings {
        zoom: 9.0,
        prompt_min_rows: 0,
        prompt_max_rows: 0,
        font_family: "  ".into(),
        font_size: 99.0,
        font_weight: 1234,
        light_theme: " ".into(),
        dark_theme: "".into(),
        theme: Some("  ".into()),
        keep_awake: true,
        ..Settings::default()
    }
    .sane();
    assert_eq!(s.zoom, 1.75);
    assert_eq!((s.prompt_min_rows, s.prompt_max_rows), (1, 1));
    assert_eq!(s.font_family, "");
    assert_eq!(s.font_size, 32.0);
    assert_eq!(s.font_weight, 900);
    assert_eq!(s.light_theme, LIGHT_THEME);
    assert_eq!(s.dark_theme, DARK_THEME);
    assert_eq!(s.theme, None);
}

#[test]
fn solarized_is_drawn_when_the_settings_name_no_theme() {
    let s = Settings::default();
    assert_eq!(
        (s.dark_theme.as_str(), s.light_theme.as_str()),
        ("Solarized Dark", "Solarized Light")
    );
}

#[test]
fn the_theme_earlier_versions_called_tsumugi_s_own_is_nightfox() {
    let s = Settings {
        light_theme: "Tsumugi".into(),
        dark_theme: " Tsumugi ".into(),
        theme: Some("Tsumugi".into()),
        ..Settings::default()
    }
    .sane();
    assert_eq!(s.light_theme, "Nightfox");
    assert_eq!(s.dark_theme, "Nightfox");
    assert_eq!(s.theme.as_deref(), Some("Nightfox"));
}

#[test]
fn the_built_in_font_named_is_the_font_left_unnamed() {
    let s = Settings {
        font_family: format!(" {} ", crate::fonts::FAMILY),
        ..Settings::default()
    }
    .sane();
    assert_eq!(s.font_family, "");
}

#[test]
fn the_theme_follows_the_system_with_a_light_and_a_dark_one_unless_one_appearance_is_chosen() {
    let s = Settings::parse("").unwrap();
    assert_eq!(s.appearance, Appearance::System);
    assert_eq!(s.light_theme, LIGHT_THEME);
    assert_eq!(s.dark_theme, DARK_THEME);
    let s = Settings::parse("light_theme = \"Latte\"\ndark_theme = \"Nord\"\n").unwrap();
    for (appearance, system, theme) in [
        (Appearance::System, ThemeKind::Light, "Latte"),
        (Appearance::System, ThemeKind::Dark, "Nord"),
        (Appearance::Light, ThemeKind::Light, "Latte"),
        (Appearance::Light, ThemeKind::Dark, "Latte"),
        (Appearance::Dark, ThemeKind::Light, "Nord"),
        (Appearance::Dark, ThemeKind::Dark, "Nord"),
    ] {
        let s = Settings {
            appearance,
            ..s.clone()
        };
        assert_eq!(s.theme_in(system), theme, "{appearance:?} in {system:?}");
    }
    let s = Settings::parse("appearance = \"light\"\n").unwrap();
    assert_eq!(s.appearance, Appearance::Light);
    assert_eq!(written_and_read(&s), s);
    assert!(Settings::parse("appearance = \"auto\"\n").is_err());
}

#[test]
fn the_one_theme_earlier_versions_named_takes_the_slot_of_its_kind_and_that_appearance() {
    let s = Settings::parse("theme = \"Nord\"\n").unwrap();
    assert_eq!(s.theme.as_deref(), Some("Nord"));
    let dark = s.clone().migrated(ThemeKind::Dark);
    assert_eq!(
        (dark.appearance, dark.dark_theme.as_str(), dark.theme),
        (Appearance::Dark, "Nord", None)
    );
    assert_eq!(dark.light_theme, LIGHT_THEME);
    let light = Settings::parse("theme = \"Latte\"\n")
        .unwrap()
        .migrated(ThemeKind::Light);
    assert_eq!(
        (light.appearance, light.light_theme.as_str()),
        (Appearance::Light, "Latte")
    );
    assert_eq!(light.dark_theme, DARK_THEME);
    // Written again, the earlier key is gone.
    let written = toml::to_string_pretty(&light).unwrap();
    assert!(!written.contains("\ntheme"), "{written}");
    assert!(written.contains("light_theme = \"Latte\""), "{written}");
    // Settings without it are left as they are.
    let none = Settings::default();
    assert_eq!(none.clone().migrated(ThemeKind::Light), none);
}

#[test]
fn the_console_s_font_comes_first_with_the_built_in_ones_behind_it() {
    let s = Settings {
        font_family: "IntoneMono Nerd Font".into(),
        ..Settings::default()
    };
    let family = s.console_font();
    assert!(family.starts_with("\"IntoneMono Nerd Font\", "), "{family}");
    assert!(family.ends_with("monospace"), "{family}");
    assert_eq!(Settings::default().console_font(), MONO);
}

#[test]
fn the_console_is_drawn_in_the_built_in_nerd_font_with_a_japanese_one_behind_it() {
    let family = Settings::default().console_font();
    assert!(
        family.starts_with(&format!("\"{}\", ", crate::fonts::FAMILY)),
        "{family}"
    );
    assert!(family.contains("\"Hiragino Kaku Gothic ProN\""), "{family}");
}

#[test]
fn settings_written_read_back_the_same() {
    let s = Settings {
        profile: "codex-review".parse().unwrap(),
        profiles: vec![
            AgentProfile {
                launch: Launch {
                    command: vec!["claude".into(), "--model".into(), "opus".into()],
                    via_shell: true,
                    env: BTreeMap::from([("FOO".into(), "1".into())]),
                    follow_theme: false,
                },
                options: AgentOptions::Claude(SessionOptions {
                    model: "opus".into(),
                    effort: "high".into(),
                    ..SessionOptions::default()
                }),
                home: Some("/Users/me/claude-work".into()),
                ..AgentProfile::builtin(Agent::Claude)
            },
            AgentProfile {
                id: "codex-review".parse().unwrap(),
                name: "Review".into(),
                ..AgentProfile::builtin(Agent::Codex)
            },
        ],
        unshared: Vec::new(),
        delegation: DelegationSettings {
            enabled: false,
            ask_opener: false,
            ..DelegationSettings::default()
        },
        auto_scale: false,
        zoom: 1.1,
        prompt_min_rows: 2,
        prompt_max_rows: 20,
        font_family: "IntoneMono Nerd Font".into(),
        font_size: 14.0,
        font_weight: 300,
        appearance: Appearance::Dark,
        light_theme: "Catppuccin Latte".into(),
        dark_theme: "Nightfox".into(),
        theme: None,
        keep_awake: false,
        notify_waiting: true,
        notify_failed: true,
        notify_done: true,
        notify_usage: false,
        usage_left: false,
        agent_in_tree: false,
        rename_sessions: true,
        restore_sessions: RestoreSessions::Always,
        hibernate_after: 45,
        tab_switch_order: TabSwitchOrder::Sequential,
        smooth_selection: false,
        focus_trail: false,
        diff_aligned: false,
        syntax_highlighting: false,
        close_successful_commands: false,
        shell: ShellLaunch {
            command: vec!["/bin/bash".into(), "-l".into()],
            env: BTreeMap::from([("LANG".into(), "C".into())]),
        },
        neovim: Launch {
            command: vec!["nvim".into(), "--listen".into(), "/tmp/n".into()],
            via_shell: false,
            env: BTreeMap::new(),
            follow_theme: false,
        },
        scratch_dir: "~/notes".into(),
        floating_terminal: FloatingTerminalSettings {
            directory: "~/work".into(),
            follow_cwd: true,
        },
        picker: PickerSettings {
            ghq: false,
            roots: vec!["~/src".into()],
            ..PickerSettings::default()
        },
        console: ConsoleSettings {
            option_as_alt: OptionAsAlt::Right,
            cursor_blink: true,
            ..Default::default()
        },
        browser: BrowserSettings {
            open_links_in_app: true,
            modifier_inverts: true,
            memory_saver: false,
            memory_saver_hours: 12,
        },
        usage: UsageSettings::default(),
        details: DetailsSettings {
            log_commits: 10,
            diff_lines: 300,
            links_kept: 20,
            links_shown: 3,
            capture_delay_seconds: 10,
        },
        panel: crate::details::DetailsLayout {
            environment: Some(crate::details::Surface {
                foot: Vec::new(),
                ..crate::details::Surface::environment()
            }),
            ..Default::default()
        },
        worktree_setup: WorktreeSetupSettings {
            run_policy: tsumugi_model::SetupRunPolicy::Skip,
            repositories: vec![RepositorySetup {
                path: "/r/api".into(),
                run_policy: tsumugi_model::SetupRunPolicy::Run,
            }],
        },
        ai_actions: AiActionsSettings {
            commit_message: Recipe {
                profile: Some("codex".parse().unwrap()),
                args: "--model x".into(),
                template: "{basePrompt} Be brief.".into(),
            },
            repositories: vec![RepositoryRecipe {
                path: "/r/api".into(),
                action: Some(tsumugi_model::AiAction::PullRequest),
                template: "{basePrompt}".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        governor: GovernorSettings {
            max_sessions: 3,
            wait_seconds: 30,
            build_jobs: 4,
            build_cache: BuildCache::Shared,
            worktree_warn_gib: 50,
            cleanup_branches: true,
            usage_guard: UsageGuardSettings {
                action: GuardAction::Pause,
                fallback_profile: Some("codex-review".parse().unwrap()),
                ..Default::default()
            },
        },
        gate: GateSettings {
            repositories: vec![RepositoryGate {
                path: "/r/api".into(),
                command: "just ci".into(),
                known_failures: vec!["flaky".into()],
            }],
        },
        finish: FinishSettings {
            repositories: vec![RepositoryFinish {
                path: "/r/api".into(),
                finish: Finish::PullRequest,
            }],
            projects: vec![ProjectFinish {
                project: "project-id".into(),
                finish: Finish::Merge,
            }],
        },
        language: "ja".into(),
        presets: vec![AgentPreset {
            name: "review".into(),
            skill: Some("review".into()),
            prompt: "Review".into(),
            ..Default::default()
        }],
        suggestions: SuggestionsSettings {
            enabled: false,
            generator: Some(Suggester {
                profile: None,
                model: "haiku".into(),
            }),
        },
        voice_input: VoiceInputSettings {
            refiner: Some(Refiner {
                profile: Some("claude".parse().unwrap()),
                model: "haiku".into(),
            }),
        },
        lessons: LessonsSettings { enabled: false },
    };
    assert_eq!(written_and_read(&s), s);
}

#[test]
fn how_shells_and_claude_code_start_is_read_from_tables_of_their_own() {
    let s = Settings::parse(
        "[shell]\ncommand = [\"/bin/bash\", \"-l\"]\n[claude]\nvia_shell = true\n[claude.env]\nFOO = \"1\"\n",
    )
    .unwrap();
    assert_eq!(s.shell.command, ["/bin/bash", "-l"]);
    let claude = s.profile_of(Agent::Claude);
    assert!(claude.launch.via_shell);
    assert_eq!(claude.launch.env.get("FOO").map(String::as_str), Some("1"));
    assert_eq!(
        Settings::parse("")
            .unwrap()
            .profile_of(Agent::Claude)
            .launch,
        Launch::default()
    );
    let s = Settings::parse("[neovim]\ncommand = [\"/opt/nvim/bin/nvim\"]\nvia_shell = true\n")
        .unwrap();
    assert_eq!(s.neovim.command, ["/opt/nvim/bin/nvim"]);
    assert!(s.neovim.via_shell);
    assert!(Settings::parse("[claude]\nvia_shel = true\n").is_err());
}

#[test]
fn a_command_keeps_no_empty_words() {
    let mut s = Settings {
        shell: ShellLaunch {
            command: vec!["  ".into(), " /bin/zsh ".into(), "".into()],
            ..ShellLaunch::default()
        },
        ..Settings::default()
    };
    s.profile_of_mut(Agent::Claude).launch.command = vec![" ".into()];
    let s = s.sane();
    assert_eq!(s.shell.command, ["/bin/zsh"]);
    assert!(s.profile_of(Agent::Claude).launch.command.is_empty());
}

#[test]
fn the_file_read_again_is_taken_in_only_when_it_reads_and_says_something_new() {
    let now = Settings::default();
    let next = reread(&now, "zoom = 1.25\n").unwrap();
    assert_eq!(next.zoom, 1.25);
    // What tsumugi wrote itself, or a file caught half written, changes nothing.
    assert_eq!(reread(&now, &toml::to_string_pretty(&now).unwrap()), None);
    assert_eq!(reread(&now, "zoom = "), None);
    assert_eq!(reread(&now, "colour = \"red\"\n"), None);
}

#[test]
fn the_picker_starts_with_one_scope_going_to_sessions_bots_and_directories_and_others_one_prefix_away()
 {
    let scopes = Settings::parse("").unwrap().picker.scopes;
    let first = &scopes[0];
    assert_eq!(first.prefix, "");
    assert_eq!(
        first.sources,
        [
            PickerSource::Sessions,
            PickerSource::Terminals,
            PickerSource::Projects,
            PickerSource::Bots,
            PickerSource::Directories
        ]
    );
    let reached: Vec<(&str, &PickerSource)> = scopes
        .iter()
        .skip(1)
        .map(|s| (s.prefix.as_str(), &s.sources[0]))
        .collect();
    assert_eq!(
        reached,
        [
            (">", &PickerSource::Actions),
            (";", &PickerSource::Files),
            ("*", &PickerSource::Resources),
            (":", &PickerSource::Worktrees),
            ("!", &PickerSource::Branches),
            ("#", &PickerSource::Conversations),
            ("&", &PickerSource::Sessions),
            ("%", &PickerSource::Bots),
        ]
    );
}

#[test]
fn scopes_written_in_the_settings_replace_the_scopes_it_starts_with() {
    let text = "[[picker.scopes]]\nname = \"Docs\"\nsources = [\"resources\", \"files\"]\n\n\
                [[picker.scopes]]\nname = \"Do\"\nprefix = \" > \"\nsources = [\"actions\"]\n";
    let scopes = Settings::parse(text).unwrap().picker.scopes;
    let named: Vec<(&str, &str)> = scopes
        .iter()
        .map(|s| (s.name.as_str(), s.prefix.as_str()))
        .collect();
    assert_eq!(named, [("Docs", ""), ("Do", ">")]);
    assert_eq!(
        scopes[0].sources,
        [PickerSource::Resources, PickerSource::Files]
    );
}

#[test]
fn a_scope_without_sources_or_a_name_is_dropped_and_none_left_starts_over() {
    let kept = |text: &str| Settings::parse(text).unwrap().picker.scopes;
    let scopes = kept(
        "[[picker.scopes]]\nname = \"Empty\"\nsources = []\n\n[[picker.scopes]]\nname = \" \"\nsources = [\"files\"]\n\n[[picker.scopes]]\nname = \"Dup\"\nsources = [\"files\", \"files\", \"actions\"]\n",
    );
    assert_eq!(scopes.len(), 1);
    assert_eq!(
        scopes[0].sources,
        [PickerSource::Files, PickerSource::Actions],
        "a source is listed once"
    );
    let scopes = kept("[[picker.scopes]]\nname = \"Empty\"\nsources = []\n");
    assert_eq!(scopes, PickerSettings::default().scopes);
}

#[test]
fn the_picker_asks_ghq_and_lists_the_folders_the_settings_name() {
    let home = std::path::Path::new("/h");
    let s = Settings::parse("").unwrap();
    assert!(s.picker.ghq);
    assert!(s.picker.root_paths(home).is_empty());
    let s =
        Settings::parse("[picker]\nghq = false\nroots = [\"~/src\", \"/work\", \" \"]\n").unwrap();
    assert!(!s.picker.ghq);
    assert_eq!(
        s.picker.root_paths(home),
        [PathBuf::from("/h/src"), PathBuf::from("/work")]
    );
}

#[test]
fn option_counts_as_alt_and_the_cursor_holds_still_unless_the_settings_say_otherwise() {
    let s = Settings::parse("").unwrap();
    assert_eq!(s.console, ConsoleSettings::default());
    assert_eq!(s.console.option_as_alt, OptionAsAlt::Both);
    assert!(!s.console.cursor_blink);
    let s = Settings::parse("[console]\noption_as_alt = \"left\"\ncursor_blink = true\n").unwrap();
    assert_eq!(s.console.option_as_alt, OptionAsAlt::Left);
    assert!(s.console.cursor_blink);
    assert!(Settings::parse("[console]\noption_as_alt = \"up\"\n").is_err());
}

#[test]
fn what_a_terminal_host_took_with_it_is_offered_back_unless_the_settings_say_otherwise() {
    assert_eq!(
        Settings::parse("").unwrap().restore_sessions,
        RestoreSessions::Ask
    );
    for (written, read) in [
        ("always", RestoreSessions::Always),
        ("never", RestoreSessions::Never),
    ] {
        let settings = Settings::parse(&format!("restore_sessions = \"{written}\"\n")).unwrap();
        assert_eq!(settings.restore_sessions, read);
        assert_eq!(read.name(), written);
    }
    assert!(Settings::parse("restore_sessions = \"sometimes\"\n").is_err());
}

#[test]
fn the_tab_switcher_lists_the_tabs_by_when_each_was_shown_unless_the_settings_say_otherwise() {
    assert_eq!(
        Settings::parse("").unwrap().tab_switch_order,
        TabSwitchOrder::Mru
    );
    let settings = Settings::parse("tab_switch_order = \"sequential\"\n").unwrap();
    assert_eq!(settings.tab_switch_order, TabSwitchOrder::Sequential);
    assert!(Settings::parse("tab_switch_order = \"random\"\n").is_err());
}

#[test]
fn a_session_waiting_failing_or_finishing_is_told_of_unless_the_settings_say_not() {
    let told = Settings::parse("").unwrap();
    assert!(told.notify_waiting && told.notify_failed && told.notify_done);
    let off =
        Settings::parse("notify_waiting = false\nnotify_failed = false\nnotify_done = false\n")
            .unwrap();
    assert!(!off.notify_waiting && !off.notify_failed && !off.notify_done);
}

#[test]
fn the_details_panel_reads_as_much_as_the_settings_say_and_at_least_one() {
    let s = Settings::parse("").unwrap();
    assert_eq!(
        (
            s.details.log_commits,
            s.details.diff_lines,
            s.details.links_kept
        ),
        (50, 2000, 100)
    );
    assert_eq!(s.details.links_shown, 5);
    assert_eq!(
        Settings::parse("[details]\nlinks_shown = 0\n")
            .unwrap()
            .details
            .links_shown,
        1
    );
    let s =
        Settings::parse("[details]\nlog_commits = 0\ndiff_lines = 9\nlinks_kept = 5000\n").unwrap();
    assert_eq!(
        (
            s.details.log_commits,
            s.details.diff_lines,
            s.details.links_kept
        ),
        (1, 9, 1000)
    );
}

pub(crate) const PROFILES: &str = r#"profile = "claude-work"

[[profiles]]
id = "claude"
name = "Claude Personal"
agent = "claude"

[[profiles]]
id = "claude-work"
name = "Claude Work"
agent = "claude"
home = "/Users/me/.local/share/tsumugi/profiles/claude-work"

[profiles.launch]
via_shell = true

[profiles.claude]
model = "opus"

[[profiles]]
id = "codex-review"
name = "Codex Review"
agent = "codex"

[profiles.codex]
sandbox_mode = "read-only"
"#;

#[test]
fn profiles_are_read_as_settings_toml_names_them() {
    let s = Settings::parse(PROFILES).unwrap();
    let ids: Vec<&str> = s.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["claude", "claude-work", "codex-review"]);
    assert_eq!(s.profile.as_str(), "claude-work");
    let work = &s.profiles[1];
    assert_eq!(work.label(), "Claude Work");
    assert_eq!(
        work.home.as_deref(),
        Some(Path::new(
            "/Users/me/.local/share/tsumugi/profiles/claude-work"
        ))
    );
    assert!(work.launch.via_shell);
    assert_eq!(work.claude().unwrap().model, "opus");
    assert_eq!(s.profiles[0].home, None);
    assert_eq!(s.profiles[2].codex().unwrap().sandbox_mode, "read-only");
    assert_eq!(written_and_read(&s), s);
}

#[test]
fn a_profile_is_polled_for_its_usage_unless_it_says_not_to() {
    let s = Settings::parse(PROFILES).unwrap();
    assert!(s.profiles.iter().all(|p| p.poll_usage));
    let off =
        Settings::parse("[[profiles]]\nid = \"claude\"\nagent = \"claude\"\npoll_usage = false\n")
            .unwrap();
    assert!(!off.profiles[0].poll_usage);
    assert_eq!(written_and_read(&off), off);
    assert!(
        !toml::to_string_pretty(&Settings::parse(PROFILES).unwrap())
            .unwrap()
            .contains("poll_usage"),
        "polling is written only when it is off"
    );
}

#[test]
fn a_profile_shows_all_usage_limits_unless_its_table_narrows_them() {
    use tsumugi_model::usage::ShownLimits;

    let s = Settings::parse(PROFILES).unwrap();
    assert!(
        s.profiles
            .iter()
            .all(|p| p.usage_limits == ShownLimits::ALL)
    );
    assert!(
        !toml::to_string_pretty(&s).unwrap().contains("usage_limits"),
        "usage_limits is omitted when every category is shown"
    );

    let narrowed = Settings::parse(
        "[[profiles]]\nid = \"claude\"\nagent = \"claude\"\n[profiles.usage_limits]\nmodels = false\n",
    )
    .unwrap();
    assert_eq!(
        narrowed.profiles[0].usage_limits,
        ShownLimits {
            session: true,
            week: true,
            models: false,
        }
    );
    let written = toml::to_string_pretty(&narrowed).unwrap();
    assert!(written.contains("[profiles.usage_limits]"), "{written}");
    assert_eq!(written_and_read(&narrowed), narrowed);
}

/// A file as versions that kept logins in connections wrote it: two
/// profiles share `work`, with one archived before them.
const CONNECTIONS: &str = r#"profile = "claude-work"

[[profiles]]
id = "claude"
agent = "claude"

[[profiles]]
id = "old"
agent = "claude"
connection = "work"
archived = true

[[profiles]]
id = "claude-work"
name = "Claude Work"
agent = "claude"
connection = "work"

[[profiles]]
id = "claude-review"
name = "Claude Review"
agent = "claude"
connection = "work"

[[profiles]]
id = "pi-local"
agent = "pi"
connection = "local"

[[profiles]]
id = "codex"
agent = "codex"
connection = "codex"

[[connections]]
id = "work"
name = "Work"
agent = "claude"
home = "/Users/me/.tsumugi/claude-work"

[[connections]]
id = "local"
agent = "pi"
home = "/Users/me/.tsumugi/pi-local"

[[connections]]
id = "unused"
agent = "codex"
home = "/Users/me/.tsumugi/unused"
archived = true
"#;

#[test]
fn a_file_written_with_connections_gives_each_profile_its_connection_s_home() {
    let s = Settings::parse(CONNECTIONS).unwrap();
    let homes: Vec<(&str, Option<&Path>)> = s
        .profiles
        .iter()
        .map(|p| (p.id.as_str(), p.home.as_deref()))
        .collect();
    assert_eq!(
        homes,
        [
            ("claude", None),
            (
                "claude-work",
                Some(Path::new("/Users/me/.tsumugi/claude-work"))
            ),
            ("claude-review", None),
            ("pi-local", Some(Path::new("/Users/me/.tsumugi/pi-local"))),
            ("codex", None),
        ]
    );
}

#[test]
fn of_profiles_sharing_a_connection_the_first_keeps_it_and_the_others_are_told_of() {
    let s = Settings::parse(CONNECTIONS).unwrap();
    assert_eq!(s.unshared, ["claude-review".parse::<ProfileId>().unwrap()]);
    assert_eq!(
        s.find_profile(&"claude-review".parse().unwrap())
            .unwrap()
            .home,
        None
    );
}

#[test]
fn a_file_written_with_connections_is_written_with_homes_and_no_connections() {
    let earlier = Settings::parse(CONNECTIONS).unwrap();
    let written = toml::to_string_pretty(&earlier).unwrap();
    let table: toml::Table = written.parse().unwrap();
    assert!(!table.contains_key("connections"), "{written}");
    assert!(!written.contains("connection ="), "{written}");
    let again = Settings::parse(&written).unwrap();
    assert_eq!(again.profiles, earlier.profiles);
    // Once written, nothing is left to tell of.
    assert!(again.unshared.is_empty());
}

#[test]
fn a_file_without_profiles_reads_as_the_profiles_tsumugi_comes_with() {
    let s = Settings::parse("").unwrap();
    assert_eq!(s, Settings::default());
    assert_eq!(s.profile, ProfileId::builtin(Agent::Claude));
    assert_eq!(s.profiles, Agent::BUILTIN.map(AgentProfile::builtin));
    assert!(s.unshared.is_empty());
}

#[test]
fn a_file_written_before_profiles_reads_its_claude_tables_as_the_claude_profile() {
    let s = Settings::parse(
        r#"[claude]
command = ["/opt/claude", "--verbose"]
via_shell = true
[claude.env]
FOO = "1"
[sessions]
model = "opus"
permission_mode = "plan"
"#,
    )
    .unwrap();
    assert_eq!(s.profile.as_str(), "claude");
    let claude = s.profile_of(Agent::Claude);
    assert_eq!(claude.id.as_str(), "claude");
    assert_eq!(claude.home, None);
    assert_eq!(claude.launch.command, ["/opt/claude", "--verbose"]);
    assert!(claude.launch.via_shell);
    assert_eq!(claude.launch.env.get("FOO").map(String::as_str), Some("1"));
    let options = claude.claude().unwrap();
    assert_eq!(
        (options.model.as_str(), options.permission_mode.as_str()),
        ("opus", "plan")
    );
    assert_eq!(
        s.profile_of(Agent::Codex).into_owned(),
        AgentProfile::builtin(Agent::Codex)
    );
}

#[test]
fn a_file_written_before_profiles_is_written_with_profiles_and_reads_back_the_same() {
    let earlier = Settings::parse(
        "agent = \"codex\"\n[claude]\nvia_shell = true\n[codex_sessions]\nmodel = \"m\"\n",
    )
    .unwrap();
    let written = toml::to_string_pretty(&earlier).unwrap();
    let table: toml::Table = written.parse().unwrap();
    for key in ["agent", "claude", "sessions", "codex", "codex_sessions"] {
        assert!(!table.contains_key(key), "{key} written:\n{written}");
    }
    assert!(table.contains_key("profiles"), "{written}");
    let again = Settings::parse(&written).unwrap();
    assert_eq!(again, earlier);
    assert_eq!(again.profile, earlier.profile);
    // Written once more, the file stays as it is.
    assert_eq!(toml::to_string_pretty(&again).unwrap(), written);
}

#[test]
fn a_file_naming_profiles_beside_the_earlier_agent_tables_is_refused_naming_them() {
    let error = Settings::parse(&format!("{PROFILES}\n[sessions]\nmodel = \"opus\"\n"))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`profiles` cannot be named beside `sessions`"),
        "{error}"
    );
    let error =
        Settings::parse("profile = \"codex\"\nagent = \"codex\"\n[codex]\nvia_shell = true\n")
            .unwrap_err()
            .to_string();
    assert!(
        error.contains("`profile` cannot be named beside `agent`, `codex`"),
        "{error}"
    );
    let error = Settings::parse(
        "[claude]\nvia_shell = true\n[[connections]]\nid = \"work\"\nagent = \"claude\"\nhome = \"/w\"\n",
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("`connections` cannot be named beside `claude`"),
        "{error}"
    );
    // The profile alone picks among the profiles tsumugi comes with.
    let s = Settings::parse("profile = \"codex\"\n").unwrap();
    assert_eq!(s.default_agent(), Agent::Codex);
}

#[test]
fn settings_whose_profiles_or_connections_do_not_hold_together_are_refused() {
    let profile = |id: &str, agent: &str, rest: &str| {
        format!("[[profiles]]\nid = \"{id}\"\nagent = \"{agent}\"\n{rest}\n")
    };
    let connection = |id: &str, agent: &str, home: &str| {
        format!("[[connections]]\nid = \"{id}\"\nagent = \"{agent}\"\nhome = \"{home}\"\n")
    };
    let cases = [
        (
            profile("claude", "claude", "") + &profile("claude", "claude", ""),
            "profile `claude` is defined twice",
        ),
        (
            profile("Claude Work", "claude", ""),
            "`Claude Work` is not a valid id",
        ),
        (
            profile("claude", "claude", "connection = \"gone\""),
            "profile `claude` names connection `gone`, which is not defined",
        ),
        (
            profile("claude", "claude", "connection = \"work\"")
                + &connection("work", "codex", "/w"),
            "profile `claude` starts Claude Code but connection `work` belongs to Codex",
        ),
        (
            profile("claude", "claude", "home = \"/w\"")
                + &profile("codex", "codex", "home = \"/w\""),
            "profiles `claude` and `codex` both keep their login in /w",
        ),
        (
            profile("claude", "claude", "home = \"~/w\""),
            "profile `claude` needs an absolute path as its home",
        ),
        (
            profile("claude", "claude", "home = \"/h\"\nconnection = \"work\"")
                + &connection("work", "claude", "/w"),
            "profile `claude` names both `connection` and `home`",
        ),
        (
            profile("claude", "claude", "[profiles.codex]\nmodel = \"m\""),
            "profile `claude` starts Claude Code and cannot hold options for Codex",
        ),
        (
            profile("claude", "claude", "") + &connection("claude", "claude", "/w"),
            "connection id `claude` is reserved for Claude Code's own environment",
        ),
        (
            profile("claude", "claude", "") + &connection("work", "claude", "w"),
            "connection `work` needs an absolute path as its home",
        ),
        (
            profile("claude", "claude", "")
                + &connection("work", "claude", "/w")
                + &connection("work", "claude", "/v"),
            "connection `work` is defined twice",
        ),
        (
            format!("profile = \"other\"\n{}", profile("claude", "claude", "")),
            "profile `other` is not defined",
        ),
        (
            format!(
                "profile = \"old\"\n{}{}",
                profile("claude", "claude", ""),
                profile("old", "claude", "archived = true")
            ),
            "profile `old` is not defined",
        ),
        (
            profile("old", "claude", "archived = true"),
            "the settings hold no profile",
        ),
    ];
    for (text, why) in cases {
        let error = Settings::parse(&text).unwrap_err().to_string();
        assert!(error.contains(why), "{text}\n{error}\ndoes not say {why}");
    }
}

#[test]
fn with_no_profile_named_the_first_profile_is_the_default() {
    let s = Settings::parse(
        "[[profiles]]\nid = \"review\"\nagent = \"codex\"\n[[profiles]]\nid = \"claude\"\nagent = \"claude\"\n",
    )
    .unwrap();
    assert_eq!(s.profile.as_str(), "review");
    assert_eq!(s.default_agent(), Agent::Codex);
}

#[test]
fn a_profile_written_archived_is_read_as_if_it_were_not_there_and_dropped_when_written() {
    let s = Settings::parse(
        "[[profiles]]\nid = \"old\"\nagent = \"claude\"\nhome = \"/o\"\narchived = true\n[[profiles]]\nid = \"review\"\nagent = \"codex\"\n[[profiles]]\nid = \"new\"\nagent = \"claude\"\nhome = \"/o\"\n",
    )
    .unwrap();
    let ids: Vec<&str> = s.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["review", "new"]);
    assert_eq!(s.profile.as_str(), "review");
    assert_eq!(s.find_profile(&"old".parse().unwrap()), None);
    let written = toml::to_string_pretty(&s).unwrap();
    assert!(!written.contains("old"), "{written}");
    assert!(!written.contains("archived"), "{written}");
}

#[test]
fn a_launch_kept_as_json_is_read_and_checked_as_the_file_is() {
    let s = Settings::parse(PROFILES).unwrap();
    let kept = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&kept).unwrap(), s);
    let mut broken: serde_json::Value = serde_json::from_str(&kept).unwrap();
    broken["profile"] = "gone".into();
    let error = serde_json::from_value::<Settings>(broken)
        .unwrap_err()
        .to_string();
    assert!(error.contains("profile `gone` is not defined"), "{error}");
}

#[test]
fn a_launch_kept_as_json_before_profiles_reads_as_the_profiles_built_from_it() {
    let kept = r#"{"agent":"codex","codex":{"command":["/opt/codex"],"via_shell":false,"env":{}},
        "codex_sessions":{"model":"m","reasoning_effort":"","approval_policy":"","sandbox_mode":""},
        "delegation":{"max_started":4},"zoom":1.0,"prompt_min_rows":3,"prompt_max_rows":12,
        "font_family":"","font_size":13.0,"font_weight":400,"appearance":"system",
        "light_theme":"Dawnfox","dark_theme":"Nightfox","keep_awake":true,"notify_waiting":false,
        "shell":{"command":[],"env":{}},"claude":{"command":[],"via_shell":true,"env":{}},
        "neovim":{"command":[],"via_shell":false,"env":{}},
        "sessions":{"model":"opus","permission_mode":"","disallowed_tools":[],"confirm_channel_warning":false},
        "scratch_dir":"","picker":{"ghq":true,"roots":[]},
        "console":{"option_as_alt":"both","cursor_blink":false},
        "details":{"log_commits":50,"diff_lines":2000,"links_kept":100,"links_shown":5,"capture_delay_seconds":5},
        "usage":{"cpu":true,"gpu":true,"memory":true,"storage":true}}"#;
    let s: Settings = serde_json::from_str(kept).unwrap();
    assert_eq!(s.default_agent(), Agent::Codex);
    assert_eq!(s.profile_of(Agent::Codex).launch.command, ["/opt/codex"]);
    assert_eq!(s.profile_of(Agent::Codex).codex().unwrap().model, "m");
    let claude = s.profile_of(Agent::Claude);
    assert!(claude.launch.via_shell);
    assert!(!claude.claude().unwrap().confirm_channel_warning);
}

#[test]
fn a_file_that_cannot_be_read_says_which_setting_and_why() {
    let cases = [
        (
            "zoom = \"big\"\n",
            "invalid type: string \"big\", expected f64\nin `zoom`\n",
        ),
        (
            "[delegation]\nenabled = 3\n",
            "invalid type: integer `3`, expected a boolean\nin `delegation.enabled`\n",
        ),
        (
            "[picker]\nnonsense = 1\n",
            "unknown field `nonsense`, expected one of `ghq`, `roots`, `scopes`\nin `picker`\n",
        ),
        (
            "profile = 3\n",
            "invalid type: integer `3`, expected a string\nin `profile`\n",
        ),
        (
            "profiles = 3\n",
            "invalid type: integer `3`, expected a sequence\nin `profiles`\n",
        ),
        (
            "[[profiles]]\nid = \"a\"\nagent = \"claude\"\nnonsense = 1\n",
            "unknown field `nonsense`, expected one of `id`, `name`, `agent`, `home`, `connection`, `launch`, `poll_usage`, `usage_limits`, `claude`, `codex`, `pi`, `opencode`, `cursor`, `antigravity`, `generic`, `archived`\nin `profiles`\n",
        ),
        (
            "profile = \"gone\"\n[[profiles]]\nid = \"a\"\nagent = \"claude\"\n",
            "profile `gone` is not defined\n",
        ),
        (
            "profiles = []\n",
            "the settings hold no profile; add one, or leave `profiles` out for the ones tsumugi comes with\n",
        ),
        // What only files written before profiles hold is read as strictly.
        (
            "claude = 3\n",
            "invalid type: integer `3`, expected struct Launch\nin `claude`\n",
        ),
        (
            "agent = \"nope\"\n",
            "unknown variant `nope`, expected one of `claude`, `codex`, `pi`, `opencode`, `cursor`, `antigravity`, `generic`\nin `agent`\n",
        ),
        (
            "[sessions]\nmodel = 3\n",
            "invalid type: integer `3`, expected a string\nin `sessions.model`\n",
        ),
        (
            "[codex_sessions]\nnonsense = 1\n",
            "unknown field `nonsense`, expected one of `model`, `reasoning_effort`, `approval_policy`, `sandbox_mode`\nin `codex_sessions`\n",
        ),
        (
            "connections = 3\n",
            "invalid type: integer `3`, expected a sequence\nin `connections`\n",
        ),
        (
            "agent = \"codex\"\nprofile = \"codex\"\n",
            "`profile` cannot be named beside `agent`, which only settings written before profiles hold; move what they say into a profile\n",
        ),
    ];
    for (text, error) in cases {
        assert_eq!(
            Settings::parse(text).unwrap_err().to_string(),
            error,
            "{text}"
        );
    }
}

#[test]
fn a_setting_the_file_should_not_hold_is_named_with_those_it_may() {
    let error = |text: &str| Settings::parse(text).unwrap_err().to_string();
    assert_eq!(
        error("nonsense = 1\n"),
        "unknown field `nonsense`, expected one of `profile`, `profiles`, `delegation`, `zoom`, `auto_scale`, `prompt_min_rows`, `prompt_max_rows`, `font_family`, `font_size`, `font_weight`, `appearance`, `light_theme`, `dark_theme`, `theme`, `keep_awake`, `notify_waiting`, `notify_failed`, `notify_done`, `notify_usage`, `usage_left`, `agent_in_tree`, `rename_sessions`, `restore_sessions`, `hibernate_after`, `tab_switch_order`, `smooth_selection`, `focus_trail`, `diff_aligned`, `syntax_highlighting`, `close_successful_commands`, `shell`, `neovim`, `scratch_dir`, `picker`, `floating_terminal`, `console`, `browser`, `details`, `usage`, `panel`, `worktree_setup`, `ai_actions`, `governor`, `gate`, `finish`, `language`, `presets`, `suggestions`, `voice_input`, `lessons`\n"
    );
    assert_eq!(
        error("[delegation]\nnonsense = 1\n"),
        "unknown field `nonsense`, expected one of `enabled`, `ask_opener`, `worker_max_turns`, `worker_max_tokens`, `worker_max_cost_usd`\nin `delegation`\n"
    );
}

#[test]
fn automatic_display_scaling_is_on_for_old_settings_and_can_be_disabled() {
    assert!(Settings::default().auto_scale);
    assert!(Settings::parse("zoom = 1.25").unwrap().auto_scale);
    let manual = Settings::parse("auto_scale = false\nzoom = 1.25").unwrap();
    assert!(!manual.auto_scale);
    let saved = toml::to_string(&manual).unwrap();
    let reloaded = Settings::parse(&saved).unwrap();
    assert!(!reloaded.auto_scale);
    assert_eq!(reloaded.zoom, 1.25);
}

#[test]
fn a_new_worktrees_setup_script_is_asked_about_unless_the_user_said_otherwise() {
    use tsumugi_model::SetupRunPolicy::{Ask, Run, Skip};
    let settings = Settings::parse("").unwrap();
    assert_eq!(settings.worktree_setup.policy_for("/r/api".as_ref()), Ask);

    let settings = Settings::parse(
        "[worktree_setup]\nrun_policy = 'skip'\n\
         [[worktree_setup.repositories]]\npath = '/r/api'\nrun_policy = 'run'\n",
    )
    .unwrap();
    assert_eq!(settings.worktree_setup.policy_for("/r/api".as_ref()), Run);
    assert_eq!(settings.worktree_setup.policy_for("/r/web".as_ref()), Skip);
    assert_eq!(written_and_read(&settings), settings);
}

#[test]
fn the_floating_terminal_starts_in_the_home_folder_unless_a_directory_is_chosen() {
    let home = std::path::Path::new("/h");
    let at = |text: &str| Settings::parse(text).unwrap().floating_dir(home);
    assert_eq!(at(""), std::path::PathBuf::from("/h"));
    assert_eq!(at("[floating_terminal]\ndirectory = \"\"\n"), home);
    assert_eq!(
        at("[floating_terminal]\ndirectory = \"~/notes\"\n"),
        std::path::PathBuf::from("/h/notes")
    );
    assert_eq!(
        at("[floating_terminal]\ndirectory = \"/srv\"\n"),
        std::path::PathBuf::from("/srv")
    );
    assert!(Settings::parse("[floating_terminal]\nnonsense = 1\n").is_err());
}

#[test]
fn a_repositorys_run_policy_is_kept_in_the_settings_and_never_read_from_its_files() {
    assert!(Settings::parse("[worktree_setup]\nrun_policy = 'sometimes'\n").is_err());
    assert!(Settings::parse("[worktree_setup]\nsetup = 'make'\n").is_err());
}

#[test]
fn sessions_are_never_hibernated_unless_the_settings_name_the_minutes() {
    assert_eq!(Settings::parse("").unwrap().hibernate_after, 0);
    assert_eq!(
        Settings::parse("hibernate_after = 30\n")
            .unwrap()
            .hibernate_after,
        30
    );
    assert!(Settings::parse("hibernate_after = -1\n").is_err());
    assert!(Settings::parse("hibernate_after = \"soon\"\n").is_err());
}

const COMMAND_AGENT: &str = r#"
[[profiles]]
id = "claude"
agent = "claude"

[[profiles]]
id = "mine"
name = "My agent"
agent = "generic"

[profiles.launch]
command = ["my-agent", "--tui"]
env = { MY_AGENT_KEY = "x" }

[profiles.generic]
prompt = "flag"
prompt_flag = "-i"
"#;

#[test]
fn a_profile_can_start_any_command_agent_by_its_command_and_how_it_takes_the_first_prompt() {
    let settings = Settings::parse(COMMAND_AGENT).unwrap();
    let mine = settings.find_profile(&"mine".parse().unwrap()).unwrap();
    assert_eq!(mine.agent(), Agent::Generic);
    assert_eq!(mine.launch.command, ["my-agent", "--tui"]);
    assert_eq!(mine.launch.env["MY_AGENT_KEY"], "x");
    let options = mine.options.generic().unwrap();
    assert_eq!(
        (options.prompt, options.prompt_flag.as_str()),
        (tsumugi_model::config::PromptDelivery::Flag, "-i")
    );
    assert_eq!(written_and_read(&settings), settings);
}

#[test]
fn a_command_agent_keeps_no_login_of_its_own_and_holds_no_other_agent_s_options() {
    let error = Settings::parse("[[profiles]]\nid = \"a\"\nagent = \"generic\"\nhome = \"/h/a\"\n")
        .unwrap_err()
        .to_string();
    assert!(error.contains("keeps no login of its own"), "{error}");
    let error = Settings::parse(
        "[[profiles]]\nid = \"a\"\nagent = \"generic\"\n[profiles.cursor]\nmodel = \"x\"\n",
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("cannot hold options for"), "{error}");
}

#[test]
fn an_agent_of_the_catalog_starts_from_its_id_without_a_profile_and_a_profile_of_that_id_replaces_it()
 {
    let settings = Settings::default();
    let gemini = settings.find_profile(&"gemini".parse().unwrap()).unwrap();
    assert_eq!(gemini.agent(), Agent::Generic);
    assert_eq!(gemini.launch.command, ["gemini"]);
    assert!(
        !settings.profiles.iter().any(|p| p.id.as_str() == "gemini"),
        "it is found, not added"
    );
    let mut own = Settings::default();
    own.profiles.push(AgentProfile {
        launch: tsumugi_model::config::Launch {
            command: vec!["/opt/gemini".into()],
            ..Default::default()
        },
        ..AgentProfile::builtin(Agent::Generic)
    });
    own.profiles.last_mut().unwrap().id = "gemini".parse().unwrap();
    let found = own.find_profile(&"gemini".parse().unwrap()).unwrap();
    assert_eq!(found.launch.command, ["/opt/gemini"]);
    assert!(
        Settings::default()
            .find_profile(&"no-such-agent".parse().unwrap())
            .is_none()
    );
}

#[test]
fn links_open_in_the_system_browser_until_the_browser_section_says_otherwise() {
    let none = Settings::default().browser;
    assert!(!none.open_links_in_app && !none.modifier_inverts);

    let chosen =
        Settings::parse("[browser]\nopen_links_in_app = true\nmodifier_inverts = true\n").unwrap();
    assert!(chosen.browser.open_links_in_app && chosen.browser.modifier_inverts);
    assert!(Settings::parse("[browser]\nnonsense = true\n").is_err());
}

#[test]
fn hidden_pages_are_freed_after_four_hours_unviewed_until_the_browser_section_says_otherwise() {
    use std::time::Duration;
    let hours = |h: u64| Some(Duration::from_secs(h * 3600));
    let none = Settings::default().browser;
    assert!(none.memory_saver);
    assert_eq!(none.memory_saver_idle(), hours(4));

    let chosen = Settings::parse("[browser]\nmemory_saver_hours = 12\n").unwrap();
    assert!(chosen.browser.memory_saver);
    assert_eq!(chosen.browser.memory_saver_idle(), hours(12));

    let off = Settings::parse("[browser]\nmemory_saver = false\n").unwrap();
    assert_eq!(off.browser.memory_saver_idle(), None);
}

#[test]
fn the_hours_a_page_goes_unviewed_are_kept_between_one_hour_and_a_week() {
    use std::time::Duration;
    let idle = |hours: u32| {
        BrowserSettings {
            memory_saver_hours: hours,
            ..BrowserSettings::default()
        }
        .memory_saver_idle()
    };
    assert_eq!(idle(0), Some(Duration::from_secs(3600)));
    assert_eq!(idle(1), Some(Duration::from_secs(3600)));
    assert_eq!(idle(168), Some(Duration::from_secs(168 * 3600)));
    assert_eq!(idle(100_000), Some(Duration::from_secs(168 * 3600)));
}

#[test]
fn prompt_suggestions_are_on_and_ask_no_model_until_one_is_chosen() {
    let settings = Settings::parse("").unwrap();
    assert!(settings.suggestions.enabled);
    assert_eq!(settings.suggestions.generator, None);

    let chosen = Settings::parse(
        "[suggestions]\nenabled = false\n[suggestions.generator]\nprofile = 'claude'\nmodel = ' haiku '\n",
    )
    .unwrap();
    assert!(!chosen.suggestions.enabled);
    let generator = chosen.suggestions.generator.unwrap();
    assert_eq!(generator.profile.unwrap().to_string(), "claude");
    assert_eq!(generator.model, "haiku", "the model's name is trimmed");
}

#[test]
fn the_model_that_corrects_dictation_is_the_host_s_choice_until_one_is_named() {
    assert_eq!(Settings::parse("").unwrap().voice_input.refiner, None);
    let chosen =
        Settings::parse("[voice_input.refiner]\nprofile = 'claude'\nmodel = ' haiku '\n").unwrap();
    let refiner = chosen.voice_input.refiner.unwrap();
    assert_eq!(refiner.profile.unwrap().to_string(), "claude");
    assert_eq!(refiner.model, "haiku", "the model's name is trimmed");
}

#[test]
fn delegation_usage_limits_are_optional_and_can_be_set_independently() {
    let defaults = Settings::default().delegation;
    assert_eq!(defaults.worker_max_turns, None);
    assert_eq!(defaults.worker_max_tokens, None);
    assert_eq!(defaults.worker_max_cost_usd, None);
    let settings: Settings =
        toml::from_str("[delegation]\nworker_max_turns = 12\nworker_max_cost_usd = 0.75\n")
            .unwrap();
    assert_eq!(settings.delegation.worker_max_turns, Some(12));
    assert_eq!(settings.delegation.worker_max_tokens, None);
    assert_eq!(settings.delegation.worker_max_cost_usd, Some(0.75));
    let launch = serde_json::to_value(&settings).unwrap();
    assert!(launch["delegation"].get("worker_max_tokens").is_none());
    assert_eq!(
        serde_json::from_value::<Settings>(launch).unwrap(),
        settings
    );
    for value in ["-1.0", "nan", "inf"] {
        assert!(
            toml::from_str::<Settings>(&format!("[delegation]\nworker_max_cost_usd = {value}\n"))
                .is_err()
        );
    }
}

#[test]
fn lessons_are_looked_for_unless_turned_off() {
    assert!(Settings::parse("").unwrap().lessons.enabled);
    assert!(
        !Settings::parse("[lessons]\nenabled = false\n")
            .unwrap()
            .lessons
            .enabled
    );
    assert!(Settings::parse("[lessons]\nnonsense = 1\n").is_err());
}

#[test]
fn ordered_fallbacks_round_trip_after_the_legacy_profile() {
    let s=Settings::parse("[governor.usage_guard]\nfallback_profile='work'\nfallback_profiles=['other']\n[[worker_tiers.light.fallbacks]]\nprofile='work'\nmodel='sonnet'\neffort='high'").unwrap();
    let saved = written_and_read(&s);
    assert_eq!(saved, s);
    assert_eq!(
        saved
            .governor
            .usage_guard
            .candidates()
            .map(|p| p.as_str())
            .collect::<Vec<_>>(),
        ["work", "other"]
    );
    assert_eq!(saved.presets[0].fallbacks[0].model, "sonnet");
}

#[test]
fn agent_reserves_round_trip_and_inherit_each_limit_independently() {
    let table = "[[governor.usage_guard.agents]]";
    assert!(
        !toml::to_string_pretty(&Settings::default())
            .unwrap()
            .contains(table)
    );
    let s = Settings::parse(&format!(
        "{table}\nagent='codex'\nweek_min_left_pct=45\n\
         {table}\nagent='codex'\nsession_min_left_pct=0\n\
         {table}\nagent='claude'\nweek_min_left_pct=201\nsession_min_left_pct=101\n\
         {table}\nagent='antigravity'"
    ))
    .unwrap();
    let guard = &s.governor.usage_guard;
    assert_eq!(guard.agents.len(), 2);
    assert_eq!(guard.session_min_left_pct_for(Agent::Codex), 0);
    assert_eq!(guard.week_min_left_pct_for(Agent::Codex), 10);
    assert_eq!(guard.session_min_left_pct_for(Agent::Claude), 100);
    assert_eq!(guard.week_min_left_pct_for(Agent::Claude), 100);
    assert_eq!(written_and_read(&s), s);
    assert!(Settings::parse(&format!("{table}\nagent='codex'\nunknown=1")).is_err());
}

#[test]
fn old_scopes_keep_their_prefixes_and_have_no_project_limit() {
    let scopes = Settings::parse(
        r#"
[[picker.scopes]]
name = "Go"
sources = ["sessions","bots","directories"]
[[picker.scopes]]
name = "Branches"
prefix = "@"
sources = ["branches"]
[[picker.scopes]]
name = "Project"
prefix = "&"
sources = ["worktrees","resources","files"]
"#,
    )
    .unwrap()
    .picker
    .scopes;
    assert_eq!(scopes[1].prefix, "@");
    assert!(!scopes[2].current_project);
}

#[test]
fn scopes_an_earlier_version_started_with_and_wrote_out_follow_the_new_ones() {
    let scope = |name: &str, prefix: &str, sources: &str| {
        format!("[[picker.scopes]]\nname = {name:?}\nprefix = {prefix:?}\nsources = [{sources}]\n")
    };
    let written = |go: &str, branches: &str| {
        [
            scope("Go", "", go),
            scope("Actions", ">", r#""actions""#),
            scope("Files", ";", r#""files""#),
            scope("Resources", "*", r#""resources""#),
            scope("Worktrees", ":", r#""worktrees""#),
            scope("Branches", branches, r#""branches""#),
            scope("Conversations", "#", r##""conversations""##),
            scope("Project", "&", r#""worktrees", "resources", "files""#),
        ]
        .concat()
    };
    let read = |text: &str| Settings::parse(text).unwrap().picker.scopes;

    let old = written(r#""sessions", "directories""#, "@");
    assert_eq!(read(&old), PickerScope::defaults());
    let own = written(r#""sessions", "directories""#, "~");
    assert_eq!(read(&own)[5].prefix, "~", "one changed is the user's own");
    assert_eq!(read(&own).len(), 8);
    let bots =
        written(r#""sessions", "bots", "directories""#, "@") + &scope("Bots", "%", r#""bots""#);
    assert_eq!(read(&bots), PickerScope::defaults());
}

#[test]
fn presets_replace_old_tiers_without_losing_other_settings() {
    let old = Settings::parse("language='ja'\n[leader]\nmax_workers=5\n[leader.discretion]\npush='decide'\n[worker_tiers.light]\nmodel='small'\n[[worker_tiers.light.fallbacks]]\nprofile='work'\n[worker_tiers.standard]\n[worker_tiers.heavy]").unwrap();
    assert_eq!(
        old.presets
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["light", "standard", "heavy"]
    );
    assert_eq!(old.presets[0].fallbacks[0].profile.as_str(), "work");
    let text = toml::to_string_pretty(&old).unwrap();
    assert!(!text.contains("[leader") && !text.contains("worker_tiers"));
    assert_eq!(Settings::parse(&text).unwrap(), old);
    assert_eq!(old.language, "ja");
    assert!(Settings::parse("[[presets]]\nname='x'\n[[presets]]\nname='x'").is_err());
    assert!(Settings::parse("[[presets]]\nname=' '").is_err());
}

#[test]
fn neovim_s_follow_theme_is_written_only_when_set() {
    let mut launch = tsumugi_model::config::Launch::default();
    let off = serde_json::to_string(&launch).unwrap();
    assert!(!off.contains("follow_theme"), "{off}");
    assert_eq!(
        serde_json::from_str::<tsumugi_model::config::Launch>(&off).unwrap(),
        launch
    );
    launch.follow_theme = true;
    let on = serde_json::to_string(&launch).unwrap();
    assert!(on.contains("\"follow_theme\":true"), "{on}");
}

#[test]
fn console_ligatures_default_on_and_only_nondefault_options_are_written() {
    let settings = Settings::parse("[console]").unwrap();
    assert!(settings.console.ligatures);
    let saved = toml::to_string(&settings).unwrap();
    assert!(!saved.contains("ligatures"));
    assert!(!saved.contains("font_features"));
    let settings = Settings::parse(
        "[console]\nligatures = false\nfont_features = [' calt ', 'liga', '-clig', 'ss01', 'bad', 'longer', '絵']",
    ).unwrap();
    assert!(!settings.console.ligatures);
    assert_eq!(
        settings.console.font_features,
        ["calt", "liga", "-clig", "ss01"]
    );
    assert_eq!(written_and_read(&settings).console, settings.console);
}

#[test]
fn console_feature_tags_are_checked_even_when_read_as_window_preferences() {
    let console: ConsoleSettings =
        toml::from_str("font_features = ['  zero ', '', 'oops!', '-liga']").unwrap();
    assert_eq!(console.font_features, ["zero", "-liga"]);
    assert!(console.ligatures);
}

#[test]
fn a_minimum_contrast_is_off_by_default_written_only_when_set_and_kept_in_range() {
    let settings = Settings::parse("[console]").unwrap();
    assert_eq!(settings.console.minimum_contrast, 1.);
    assert!(
        !toml::to_string(&settings)
            .unwrap()
            .contains("minimum_contrast")
    );
    for (written, read) in [("4.5", 4.5), ("3", 3.), ("0", 1.), ("99", 21.), ("nan", 1.)] {
        let text = format!("[console]\nminimum_contrast = {written}\n");
        let settings = Settings::parse(&text).unwrap();
        assert_eq!(settings.console.minimum_contrast, read, "{written}");
        assert_eq!(written_and_read(&settings).console, settings.console);
    }
}

#[test]
fn unfocused_consoles_are_dimmed_unless_turned_off_and_only_that_is_written() {
    let settings = Settings::parse("[console]").unwrap();
    assert!(settings.console.dim_unfocused);
    assert!(
        !toml::to_string(&settings)
            .unwrap()
            .contains("dim_unfocused")
    );
    let settings = Settings::parse("[console]\ndim_unfocused = false\n").unwrap();
    assert!(!settings.console.dim_unfocused);
    assert_eq!(written_and_read(&settings).console, settings.console);
}

#[test]
fn osc52_defaults_to_write_only_and_can_be_disabled() {
    for text in ["[console]", "[console]\nosc52 = 'write'"] {
        let settings = Settings::parse(text).unwrap();
        assert_eq!(settings.console.osc52, Osc52::Write);
        assert!(!toml::to_string(&settings).unwrap().contains("osc52"));
    }
    let settings = Settings::parse("[console]\nosc52 = 'disabled'").unwrap();
    assert_eq!(written_and_read(&settings).console.osc52, Osc52::Disabled);
    assert!(Settings::parse("[console]\nosc52 = 'read'").is_err());
}

#[test]
fn floating_shells_follow_the_pane_only_by_choice_and_omit_the_default() {
    let settings = Settings::parse("").unwrap();
    assert!(!settings.floating_terminal.follow_cwd);
    assert!(!toml::to_string(&settings).unwrap().contains("follow_cwd"));
    let enabled = Settings::parse("[floating_terminal]\nfollow_cwd = true").unwrap();
    assert!(written_and_read(&enabled).floating_terminal.follow_cwd);
}

#[test]
fn only_unchanged_picker_scopes_gain_terminals_when_settings_are_read_again() {
    let mut old = Settings::default();
    for scope in &mut old.picker.scopes {
        scope.sources.retain(|s| *s != PickerSource::Terminals);
    }
    assert_eq!(
        written_and_read(&old).picker.scopes,
        PickerScope::defaults()
    );
    old.picker.scopes[0].name = "Jump".into();
    assert_eq!(written_and_read(&old).picker.scopes, old.picker.scopes);
    assert!(
        !toml::to_string(&Settings::default())
            .unwrap()
            .contains("[[picker.scopes]]")
    );
}

#[test]
fn cursor_trail_is_on_by_default_and_only_written_when_disabled() {
    let default = Settings::parse("").unwrap();
    assert!(default.console.cursor_trail);
    assert!(!toml::to_string(&default).unwrap().contains("cursor_trail"));
    let off = Settings::parse("[console]\ncursor_trail = false").unwrap();
    assert!(!written_and_read(&off).console.cursor_trail);
}

#[test]
fn focus_trail_defaults_on_and_only_saves_the_opt_out() {
    let settings = Settings::parse("").unwrap();
    assert!(settings.focus_trail);
    assert!(!toml::to_string(&settings).unwrap().contains("focus_trail"));
    let off = Settings::parse("focus_trail = false").unwrap();
    assert!(!written_and_read(&off).focus_trail);
}

#[test]
fn smooth_selection_defaults_on_and_only_saves_the_opt_out() {
    let settings = Settings::parse("").unwrap();
    assert!(settings.smooth_selection);
    assert!(
        !toml::to_string(&settings)
            .unwrap()
            .contains("smooth_selection")
    );
    let off = Settings::parse("smooth_selection = false").unwrap();
    assert!(!written_and_read(&off).smooth_selection);
}

#[test]
fn diff_aligned_defaults_on_and_only_saves_the_opt_out() {
    let settings = Settings::parse("").unwrap();
    assert!(settings.diff_aligned);
    assert!(!toml::to_string(&settings).unwrap().contains("diff_aligned"));
    assert!(!written_and_read(&Settings::parse("diff_aligned = false").unwrap()).diff_aligned);
}

#[test]
fn syntax_highlighting_defaults_on_and_only_saves_the_opt_out() {
    let settings = Settings::parse("").unwrap();
    assert!(settings.syntax_highlighting);
    let saved = toml::to_string(&settings).unwrap();
    assert!(!saved.contains("syntax_highlighting"));
    let off = Settings::parse("syntax_highlighting = false").unwrap();
    assert!(!written_and_read(&off).syntax_highlighting);
}
