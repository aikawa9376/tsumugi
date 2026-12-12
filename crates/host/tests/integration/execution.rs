use std::path::Path;
use tsumugi_host::delegation::launch::Delegation;
use tsumugi_host::environment::{self, Environment};
use tsumugi_host::execution::{ModelSource, ResolvedLaunch, StartRequest};
use tsumugi_host::settings::Settings;
use tsumugi_model::Agent;
use tsumugi_model::{AgentPermissions, CustomPermissions, SessionId};

thread_local! {
    // Keep generated launch assets until the test has checked their contents.
    static LAUNCH_ROOT: tempfile::TempDir = tempfile::tempdir().unwrap();
}

fn resolve(
    settings: &Settings,
    request: StartRequest,
    program: &Path,
) -> Result<ResolvedLaunch, String> {
    LAUNCH_ROOT.with(|root| {
        let environment = Environment::at("test", root.path()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(environment::run(Some(environment), async {
                tsumugi_host::execution::resolve(settings, request, program)
            }))
    })
}

fn request(agent: Agent, model: Option<&str>) -> StartRequest {
    StartRequest {
        agent,
        model: model.map(String::from),
        name: "review".into(),
        cwd: "/repo".into(),
        prompt: "Review the changes".into(),
        ..Default::default()
    }
}

#[test]
fn an_unsaved_claude_conversation_starts_with_its_id_and_resume_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let id = tsumugi_model::SessionId::new().to_string();
    let mut asked = request(Agent::Claude, None);
    asked.cwd = dir.path().into();
    asked.resume = Some(id.clone());
    let launch = resolve(&Settings::default(), asked, Path::new("/tsumugi")).unwrap();
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|w| w == ["--session-id", &id])
    );
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|w| w == ["--", "Review the changes"])
    );
    assert!(!launch.spawn.args.iter().any(|w| w == "--resume"));
}

#[test]
fn a_codex_resume_does_not_put_the_prompt_on_its_command_line() {
    let mut asked = request(Agent::Codex, None);
    asked.resume = Some("thread".into());
    let launch = resolve(&Settings::default(), asked, Path::new("/tsumugi")).unwrap();
    assert!(!launch.spawn.args.iter().any(|w| w == "Review the changes"));
}

/// `settings` with the command agent's profile naming a program every machine
/// has, which it needs to start at all.
fn with_a_command(mut settings: Settings) -> Settings {
    settings.profile_of_mut(Agent::Generic).launch.command = vec!["sh".into()];
    settings
}

#[test]
fn automatic_agent_launches_record_the_current_time_and_preserve_explicit_start_times() {
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    };
    for agent in [Agent::Claude, Agent::Codex] {
        let before = now();
        let launch = resolve(
            &Settings::default(),
            request(agent, None),
            Path::new("/tsumugi"),
        )
        .unwrap();
        let started: u64 = tsumugi_term::tags::value(&launch.spawn.tags, "tsumugi.started")
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (before..=now()).contains(&started),
            "unexpected start time: {started}"
        );

        let mut explicit = request(agent, None);
        explicit.started_ms = 1234;
        let launch = resolve(&Settings::default(), explicit, Path::new("/tsumugi")).unwrap();
        assert_eq!(
            tsumugi_term::tags::value(&launch.spawn.tags, "tsumugi.started").as_deref(),
            Some("1234")
        );
    }
}

#[test]
fn a_task_model_overrides_only_the_target_session() {
    let mut settings = Settings::default();
    settings
        .profile_of_mut(Agent::Claude)
        .claude_mut()
        .unwrap()
        .model = "opus".into();
    let before = settings.clone();
    let first = resolve(
        &settings,
        request(Agent::Claude, Some("haiku")),
        Path::new("/tsumugi"),
    )
    .unwrap();
    let second = resolve(
        &settings,
        request(Agent::Claude, None),
        Path::new("/tsumugi"),
    )
    .unwrap();

    assert_eq!(first.model.as_deref(), Some("haiku"));
    assert_eq!(first.model_source, ModelSource::Explicit);
    assert_eq!(second.model.as_deref(), Some("opus"));
    assert_eq!(second.model_source, ModelSource::Settings);
    assert_eq!(settings, before);
}

#[test]
fn switching_agent_does_not_inherit_the_parent_model() {
    let mut settings = Settings::default();
    settings
        .profile_of_mut(Agent::Claude)
        .claude_mut()
        .unwrap()
        .model = "opus".into();
    let launch = resolve(
        &settings,
        request(Agent::Codex, None),
        Path::new("/tsumugi"),
    )
    .unwrap();

    assert_eq!(launch.agent, Agent::Codex);
    assert_eq!(launch.model, None);
    assert_eq!(launch.model_source, ModelSource::AgentDefault);
    assert!(!launch.spawn.args.iter().any(|a| a == "opus"));
}

#[test]
fn a_model_value_is_not_split_by_the_shell() {
    let mut settings = Settings::default();
    settings.profile_of_mut(Agent::Codex).launch.via_shell = true;
    let model = "custom model; $(touch never)";
    let launch = resolve(
        &settings,
        request(Agent::Codex, Some(model)),
        Path::new("/tsumugi"),
    )
    .unwrap();

    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--model", model])
    );
    assert_eq!(launch.model.as_deref(), Some(model));
    assert_eq!(launch.spawn.cwd, Path::new("/repo"));
}

#[test]
fn an_empty_explicit_model_is_rejected_instead_of_using_a_default() {
    assert!(
        resolve(
            &Settings::default(),
            request(Agent::Claude, Some("  ")),
            Path::new("/tsumugi")
        )
        .is_err()
    );
}

#[test]
fn all_launch_arguments_and_environment_use_the_given_settings_snapshot() {
    let mut settings = Settings::default();
    settings.profile_of_mut(Agent::Codex).launch.command = vec!["/custom/codex".into()];
    settings
        .profile_of_mut(Agent::Codex)
        .launch
        .env
        .insert("CODEX_HOME".into(), "/custom/home".into());
    settings
        .profile_of_mut(Agent::Codex)
        .codex_mut()
        .unwrap()
        .model = "chosen-model".into();
    let launch = resolve(
        &settings,
        request(Agent::Codex, None),
        Path::new("/tsumugi"),
    )
    .unwrap();

    assert_eq!(launch.spawn.program, "/custom/codex");
    assert!(
        launch
            .spawn
            .env
            .contains(&("CODEX_HOME".into(), "/custom/home".into()))
    );
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--model", "chosen-model"])
    );
}

#[test]
fn a_read_only_session_keeps_its_permissions_when_its_model_changes() {
    let mut settings = Settings::default();
    settings
        .profile_of_mut(Agent::Codex)
        .codex_mut()
        .unwrap()
        .sandbox_mode = "danger-full-access".into();
    let mut request = request(Agent::Codex, Some("review-model"));
    request.permissions = AgentPermissions::ReadOnly;
    let launch = resolve(&settings, request, Path::new("/tsumugi")).unwrap();
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--sandbox", "read-only"])
    );
    assert!(!launch.spawn.args.iter().any(|a| a == "danger-full-access"));
    assert_eq!(launch.model.as_deref(), Some("review-model"));
}

#[test]
fn removed_reader_settings_are_rejected_instead_of_reinterpreted() {
    assert!(Settings::parse("[readers]\nmodel = 'haiku'\n").is_err());
    assert!(Settings::parse("[codex_readers]\nmodel = 'review-model'\n").is_err());
}

#[test]
fn a_read_only_claude_session_is_denied_editing_tools_and_writes_to_its_directory() {
    let mut settings = Settings::default();
    settings
        .profile_of_mut(Agent::Claude)
        .claude_mut()
        .unwrap()
        .permission_mode = "bypassPermissions".into();
    settings
        .profile_of_mut(Agent::Claude)
        .claude_mut()
        .unwrap()
        .disallowed_tools = vec!["WebFetch".into()];
    let mut request = request(Agent::Claude, Some("review-model"));
    request.permissions = AgentPermissions::ReadOnly;
    let launch = resolve(&settings, request, Path::new("/tsumugi")).unwrap();
    let flag = |name: &str| {
        launch
            .spawn
            .args
            .windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
    };
    assert_eq!(
        flag("--disallowedTools").as_deref(),
        Some("WebFetch,Edit,Write,NotebookEdit")
    );
    let enforced: serde_json::Value =
        serde_json::from_str(&flag("--settings").expect("read-only settings")).unwrap();
    assert_eq!(enforced["sandbox"]["enabled"], true);
    assert_eq!(enforced["sandbox"]["failIfUnavailable"], true);
    assert_eq!(enforced["sandbox"]["allowUnsandboxedCommands"], false);
    assert_eq!(
        enforced["sandbox"]["filesystem"]["denyWrite"],
        serde_json::json!(["/repo"])
    );
    assert_eq!(launch.model.as_deref(), Some("review-model"));
}

#[test]
fn only_a_read_only_claude_session_carries_enforcement_settings() {
    let launch = resolve(
        &Settings::default(),
        request(Agent::Claude, None),
        Path::new("/tsumugi"),
    )
    .unwrap();
    assert!(!launch.spawn.args.iter().any(|arg| arg == "--settings"));
}

#[test]
fn custom_permissions_do_not_cross_providers_or_replace_the_model() {
    let permissions = AgentPermissions::Custom(Box::new(CustomPermissions::Codex {
        approval_policy: "on-request".into(),
        sandbox_mode: "workspace-write".into(),
    }));
    let mut codex = request(Agent::Codex, Some("chosen"));
    codex.permissions = permissions.clone();
    let launch = resolve(&Settings::default(), codex, Path::new("/tsumugi")).unwrap();
    assert_eq!(launch.model.as_deref(), Some("chosen"));
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--sandbox", "workspace-write"])
    );
    let mut claude = request(Agent::Claude, None);
    claude.permissions = permissions;
    assert!(resolve(&Settings::default(), claude, Path::new("/tsumugi")).is_err());
}

fn recorded(parent: Option<SessionId>) -> Delegation {
    Delegation::new(
        SessionId::new(),
        parent,
        "/private/delegation".into(),
        "test-secret-token".into(),
    )
}

#[test]
fn a_recorded_session_carries_its_credential_in_the_environment_alone() {
    for agent in Agent::ALL {
        let mut request = request(agent, None);
        request.delegation = Some(recorded(None));
        request
            .env
            .push(("TSUMUGI_DELEGATION_TOKEN".into(), "outer-token".into()));
        let mut settings = with_a_command(Settings::default());
        for launch in settings.profiles.iter_mut().map(|p| &mut p.launch) {
            launch
                .env
                .insert("TSUMUGI_DELEGATION_TOKEN".into(), "configured-token".into());
        }
        let launch = resolve(&settings, request, Path::new("/bin/tsumugi")).unwrap();
        let credentials: Vec<_> = launch
            .spawn
            .env
            .iter()
            .filter(|(name, _)| name == "TSUMUGI_DELEGATION_TOKEN")
            .collect();
        assert_eq!(
            credentials,
            [&(
                "TSUMUGI_DELEGATION_TOKEN".into(),
                "test-secret-token".into()
            )]
        );
        assert!(
            launch
                .spawn
                .args
                .iter()
                .chain(&launch.spawn.tags)
                .all(|arg| !arg.contains("test-secret-token"))
        );
    }
}

#[test]
fn claude_code_reaches_tsumugi_through_its_mcp_server_loaded_as_a_channel() {
    let mut request = request(Agent::Claude, None);
    request.delegation = Some(recorded(None));
    let launch = resolve(&Settings::default(), request, Path::new("/bin/tsumugi")).unwrap();
    let args = &launch.spawn.args;
    let config = args
        .windows(2)
        .find(|pair| pair[0] == "--mcp-config")
        .unwrap();
    let config: serde_json::Value = serde_json::from_str(&config[1]).unwrap();
    assert_eq!(
        config["mcpServers"]["tsumugi"]["args"],
        serde_json::json!(["mcp", "--channel"])
    );
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--dangerously-load-development-channels", "server:tsumugi"])
    );
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--allowedTools", "mcp__tsumugi__*"])
    );
    let told = args
        .windows(2)
        .find(|pair| pair[0] == "--append-system-prompt")
        .unwrap();
    assert!(
        told[1].contains("/bin/tsumugi terminal start"),
        "{}",
        told[1]
    );
    assert!(told[1].contains("ordinary command tools"));
    assert!(told[1].contains("user needs to see or interact"));
}

#[test]
fn codex_reaches_tsumugi_through_its_mcp_server_and_keeps_its_own_instructions() {
    let mut request = request(Agent::Codex, None);
    request.delegation = Some(recorded(Some(SessionId::new())));
    request.developer_instructions = Some("Be terse.".into());
    let launch = resolve(&Settings::default(), request, Path::new("/bin/tsumugi")).unwrap();
    let args = &launch.spawn.args;
    assert!(
        args.iter()
            .any(|arg| arg == "mcp_servers.tsumugi.required=true")
    );
    let instructions = args
        .iter()
        .find(|arg| arg.starts_with("developer_instructions="))
        .unwrap();
    assert!(instructions.contains("Be terse."), "{instructions}");
    assert!(instructions.contains("start_session"), "{instructions}");
    assert!(
        instructions.contains("ordinary command tools"),
        "{instructions}"
    );
    assert!(instructions.contains("short tests"), "{instructions}");
    assert!(
        instructions.contains("user needs to see or interact"),
        "{instructions}"
    );
    assert!(
        instructions.contains("/bin/tsumugi terminal start"),
        "{instructions}"
    );
}

#[test]
fn a_launch_tsumugi_keeps_no_record_of_carries_no_mcp_server() {
    for agent in Agent::ALL {
        let launch = resolve(
            &with_a_command(Settings::default()),
            request(agent, None),
            Path::new("/bin/tsumugi"),
        )
        .unwrap();
        assert!(launch.spawn.args.iter().all(|arg| !arg.contains("mcp")));
        assert!(
            launch
                .spawn
                .env
                .iter()
                .all(|(name, _)| !name.starts_with("TSUMUGI_DELEGATION"))
        );
    }
}

#[test]
fn a_read_only_pi_session_is_given_only_the_tools_that_read() {
    let mut settings = Settings::default();
    settings.profile_of_mut(Agent::Pi).pi_mut().unwrap().tools =
        vec!["read".into(), "bash".into(), "edit".into()];
    let mut request = request(Agent::Pi, Some("fake/slow"));
    request.permissions = AgentPermissions::ReadOnly;
    let launch = resolve(&settings, request, Path::new("/tsumugi")).unwrap();
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--tools", "read,grep,find,ls"])
    );
    assert!(!launch.spawn.args.iter().any(|a| a.contains("bash")));
    assert_eq!(launch.model.as_deref(), Some("fake/slow"));
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--model", "fake/slow"])
    );
}

#[test]
fn custom_pi_permissions_are_the_tools_it_is_given() {
    let mut pi = request(Agent::Pi, None);
    pi.permissions = AgentPermissions::Custom(Box::new(CustomPermissions::Pi {
        tools: vec!["read".into(), "bash".into()],
    }));
    let launch = resolve(&Settings::default(), pi, Path::new("/tsumugi")).unwrap();
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|a| a == ["--tools", "read,bash"])
    );
    let mut codex = request(Agent::Codex, None);
    codex.permissions = AgentPermissions::Custom(Box::new(CustomPermissions::Pi {
        tools: vec!["read".into()],
    }));
    assert!(resolve(&Settings::default(), codex, Path::new("/tsumugi")).is_err());
}

#[test]
fn a_pi_session_given_its_tools_keeps_tsumugi_s_when_it_carries_a_credential() {
    let tools = |permissions: AgentPermissions, delegated: bool| {
        let mut request = request(Agent::Pi, None);
        request.permissions = permissions;
        request.delegation = delegated.then(|| recorded(None));
        let launch = resolve(&Settings::default(), request, Path::new("/tsumugi")).unwrap();
        launch
            .spawn
            .args
            .windows(2)
            .find(|pair| pair[0] == "--tools")
            .map(|pair| pair[1].clone())
    };
    let custom = || {
        AgentPermissions::Custom(Box::new(CustomPermissions::Pi {
            tools: vec!["read".into(), "bash".into()],
        }))
    };
    assert_eq!(
        tools(AgentPermissions::ReadOnly, true).as_deref(),
        Some("read,grep,find,ls,mcp__tsumugi__*")
    );
    assert_eq!(
        tools(custom(), true).as_deref(),
        Some("read,bash,mcp__tsumugi__*")
    );
    assert_eq!(tools(custom(), false).as_deref(), Some("read,bash"));
    assert_eq!(tools(AgentPermissions::Default, true), None);

    let mut settings = Settings::default();
    settings.profile_of_mut(Agent::Pi).pi_mut().unwrap().tools = vec!["read".into()];
    let mut request = request(Agent::Pi, None);
    request.delegation = Some(recorded(None));
    let launch = resolve(&settings, request, Path::new("/tsumugi")).unwrap();
    assert!(
        launch
            .spawn
            .args
            .windows(2)
            .any(|pair| pair == ["--tools", "read,mcp__tsumugi__*"])
    );
}

#[test]
fn pi_reaches_tsumugi_through_the_extension_tsumugi_writes_for_it() {
    let mut request = request(Agent::Pi, None);
    request.delegation = Some(recorded(None));
    let launch = resolve(&Settings::default(), request, Path::new("/bin/tsumugi")).unwrap();
    let args = &launch.spawn.args;
    let extension = args.windows(2).find(|pair| pair[0] == "-e").unwrap();
    let script = std::fs::read_to_string(&extension[1]).unwrap();
    // The other tests here write the same file at once, naming tsumugis of
    // their own; which tsumugi it names is the adapter's tests' to pin.
    assert!(
        script.contains("const TSUMUGI = ") && script.contains("registerMcpServer"),
        "{script}"
    );
    assert!(args.iter().any(|arg| arg == "--skill"));
    let told = args
        .windows(2)
        .find(|pair| pair[0] == "--append-system-prompt")
        .unwrap();
    assert!(told[1].contains("start_session"), "{}", told[1]);
    assert!(
        launch
            .spawn
            .env
            .iter()
            .any(|(name, _)| name == "TSUMUGI_DELEGATION_TOKEN")
    );
    let prompt = args.iter().position(|arg| arg == "--").unwrap();
    assert_eq!(args[prompt + 1..], ["Review the changes"]);
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--session-id", launch.conversation.as_str()])
    );
}

/// The configuration an OpenCode launch hands OpenCode for the run.
fn opencode_config(launch: &tsumugi_host::execution::ResolvedLaunch) -> serde_json::Value {
    let (_, content) = launch
        .spawn
        .env
        .iter()
        .find(|(name, _)| name == "OPENCODE_CONFIG_CONTENT")
        .expect("configuration for the run");
    serde_json::from_str(content).unwrap()
}

#[test]
fn a_read_only_opencode_session_plans_reads_no_project_configuration_and_its_denies_win() {
    let mut settings = Settings::default();
    let options = settings
        .profile_of_mut(Agent::OpenCode)
        .opencode_mut()
        .unwrap();
    options.auto = true;
    options.model = "fake/slow".into();
    let mut request = request(Agent::OpenCode, None);
    request.permissions = AgentPermissions::ReadOnly;
    let launch = resolve(&settings, request, Path::new("/tsumugi")).unwrap();
    assert!(!launch.spawn.args.iter().any(|a| a == "--auto"));
    assert_eq!(launch.model.as_deref(), Some("fake/slow"));
    assert!(
        launch
            .spawn
            .env
            .contains(&("OPENCODE_DISABLE_PROJECT_CONFIG".into(), "1".into())),
        "{:?}",
        launch.spawn.env
    );
    let config = opencode_config(&launch);
    assert_eq!(config["default_agent"], "plan");
    assert_eq!(config["model"], "fake/slow");
    // OpenCode takes every document's rules for all agents, then every
    // document's for the agent run, the last that matches deciding; tsumugi's
    // document loads last, after one that allows the agent everything. Started
    // with a prompt, OpenCode runs as build, its own default.
    let allowing = serde_json::json!([{"action": "*", "resource": "*", "effect": "allow"}]);
    for agent in ["plan", "build"] {
        let rules: Vec<&serde_json::Value> = [&allowing, &config["permissions"]]
            .into_iter()
            .chain([&allowing, &config["agents"][agent]["permissions"]])
            .flat_map(|rules| rules.as_array().unwrap())
            .collect();
        let decided = |action: &str| {
            rules
                .iter()
                .rfind(|rule| rule["action"] == "*" || rule["action"] == action)
                .map(|rule| rule["effect"].as_str().unwrap())
        };
        assert_eq!(decided("edit"), Some("deny"), "{agent}");
        assert_eq!(decided("shell"), Some("deny"), "{agent}");
        assert_eq!(decided("read"), Some("allow"), "{agent}");
    }
}

#[test]
fn custom_opencode_permissions_are_its_agent_rules_and_auto_approval() {
    let rule = tsumugi_model::config::OpenCodeRule {
        action: "shell".into(),
        resource: "git *".into(),
        effect: "allow".into(),
    };
    let mut opencode = request(Agent::OpenCode, None);
    opencode.permissions = AgentPermissions::Custom(Box::new(CustomPermissions::OpenCode {
        primary: "review".into(),
        permissions: vec![rule.clone()],
        auto: true,
    }));
    let launch = resolve(&Settings::default(), opencode, Path::new("/tsumugi")).unwrap();
    assert!(launch.spawn.args.iter().any(|a| a == "--auto"));
    let config = opencode_config(&launch);
    assert_eq!(config["default_agent"], "review");
    assert_eq!(config["permissions"], serde_json::json!([rule]));
    let mut pi = request(Agent::Pi, None);
    pi.permissions = AgentPermissions::Custom(Box::new(CustomPermissions::OpenCode {
        primary: String::new(),
        permissions: Vec::new(),
        auto: false,
    }));
    assert!(resolve(&Settings::default(), pi, Path::new("/tsumugi")).is_err());
}

#[test]
fn opencode_reaches_tsumugi_through_its_server_and_the_plugin_tsumugi_writes_for_it() {
    let mut settings = Settings::default();
    settings
        .profile_of_mut(Agent::OpenCode)
        .opencode_mut()
        .unwrap()
        .permissions = vec![tsumugi_model::config::OpenCodeRule {
        action: "*".into(),
        resource: "*".into(),
        effect: "ask".into(),
    }];
    let mut request = request(Agent::OpenCode, None);
    request.delegation = Some(recorded(None));
    let launch = resolve(&settings, request, Path::new("/bin/tsumugi")).unwrap();
    let config = opencode_config(&launch);
    assert_eq!(
        config["mcp"]["servers"]["tsumugi"],
        serde_json::json!({"type": "local", "command": ["/bin/tsumugi", "mcp"], "codemode": false})
    );
    // Asked of every tool, tsumugi's are still allowed: the last rule wins.
    assert_eq!(
        config["permissions"].as_array().unwrap().last(),
        Some(&serde_json::json!({"action": "tsumugi_*", "resource": "*", "effect": "allow"}))
    );
    let plugin = Path::new(config["plugins"][0].as_str().unwrap());
    let script = std::fs::read_to_string(plugin.join("index.js")).unwrap();
    assert!(script.contains("const TSUMUGI = "), "{script}");
    let instructions = Path::new(config["instructions"][0].as_str().unwrap());
    assert!(instructions.starts_with(plugin.with_file_name("instructions")));
    let told = std::fs::read_to_string(instructions).unwrap();
    assert!(told.contains("start_session"), "{told}");
    let args = &launch.spawn.args;
    assert!(args.iter().any(|a| a == "--standalone"));
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--session", launch.conversation.as_str()])
    );
    assert_eq!(
        args.last().map(String::as_str),
        Some("--prompt=Review the changes")
    );
    assert!(
        launch
            .spawn
            .env
            .iter()
            .any(|(name, _)| name == "TSUMUGI_DELEGATION_TOKEN")
    );
    assert!(
        !args.iter().any(|a| a.contains("tsumugi-config")),
        "{args:?}"
    );
}

#[test]
fn a_session_is_told_to_name_itself_unless_a_person_named_it_or_the_user_said_not() {
    let told = |name_given: bool, settings: &str| {
        let mut request = request(Agent::Claude, None);
        request.delegation = Some(recorded(None));
        request.name_given = name_given;
        let settings = Settings::parse(settings).unwrap();
        let launch = resolve(&settings, request, Path::new("/bin/tsumugi")).unwrap();
        let args = launch.spawn.args;
        let told = args
            .windows(2)
            .find(|pair| pair[0] == "--append-system-prompt")
            .unwrap()[1]
            .clone();
        told.contains("rename_session")
    };
    assert!(told(false, ""));
    assert!(!told(true, ""));
    assert!(!told(false, "rename_sessions = false\n"));
}

fn command_agent(command: &[&str], id: &str) -> Settings {
    let mut settings = Settings::default();
    let mut profile = tsumugi_model::profile::AgentProfile::builtin(Agent::Generic);
    profile.id = id.parse().unwrap();
    profile.launch.command = command.iter().map(|word| word.to_string()).collect();
    settings.profiles = vec![profile];
    settings
}

fn asking(id: &str) -> StartRequest {
    StartRequest {
        profile: Some(id.parse().unwrap()),
        ..request(Agent::Generic, None)
    }
}

#[test]
fn a_command_agent_starts_the_profile_s_command_with_the_first_prompt_after_its_arguments() {
    let settings = command_agent(&["sh", "-e"], "mine");
    let launch = resolve(&settings, asking("mine"), Path::new("/tsumugi")).unwrap();
    assert_eq!(launch.spawn.program, "sh");
    assert_eq!(launch.spawn.args, ["-e", "Review the changes"]);
    assert_eq!(launch.agent, Agent::Generic);
}

#[test]
fn a_command_agent_that_names_no_command_is_refused_saying_where_to_name_one() {
    let error = resolve(
        &command_agent(&[], "mine"),
        asking("mine"),
        Path::new("/tsumugi"),
    )
    .unwrap_err();
    assert!(
        error.contains("`mine`") && error.contains("launch.command"),
        "{error}"
    );
}

#[test]
fn a_command_agent_whose_program_is_not_installed_is_refused_naming_the_program_and_where_to_read_how_to_install_it()
 {
    let settings = command_agent(&["tsumugi-test-no-such-gemini"], "gemini");
    let error = resolve(&settings, asking("gemini"), Path::new("/tsumugi")).unwrap_err();
    assert!(error.contains("`tsumugi-test-no-such-gemini`"), "{error}");
    assert!(error.contains("not found"), "{error}");
    assert!(
        error.contains("https://github.com/google-gemini/gemini-cli"),
        "{error}"
    );
    let error = resolve(
        &command_agent(&["tsumugi-test-no-such-cli"], "mine"),
        asking("mine"),
        Path::new("/tsumugi"),
    )
    .unwrap_err();
    assert!(!error.contains("see https://"), "{error}");
}

#[test]
fn a_command_agent_cannot_be_kept_read_only() {
    let mut request = asking("mine");
    request.permissions = AgentPermissions::ReadOnly;
    let error = resolve(
        &command_agent(&["sh"], "mine"),
        request,
        Path::new("/tsumugi"),
    )
    .unwrap_err();
    assert!(error.contains("read-only"), "{error}");
}

fn with_connectors(agent: Agent) -> StartRequest {
    let mut request = request(agent, None);
    request.delegation = Some(recorded(None));
    // The persona is made with the bot's, which knows whether its agent takes
    // the connectors' servers.
    request.persona = Some(format!(
        "You are R.\n\n{}",
        tsumugi_model::bot::connectors_told(
            &["slack".into()],
            tsumugi_model::connector::taken_by(agent)
        )
    ));
    request.connectors = Some(tsumugi_host::execution::BotConnectors {
        bot: "b1".into(),
        ids: vec!["slack".into()],
    });
    request
}

#[test]
fn claude_code_as_a_bot_with_a_connector_is_given_a_local_proxy_and_never_a_secret() {
    let launch = resolve(
        &Settings::default(),
        with_connectors(Agent::Claude),
        Path::new("/bin/tsumugi"),
    )
    .unwrap();
    let all = launch.spawn.args.join("\n");
    // The proxy knows the address, and is handed the session's credential.
    assert!(!all.contains("https://mcp.slack.com/mcp"), "{all}");
    let config = launch
        .spawn
        .args
        .iter()
        .filter_map(|arg| arg.strip_prefix("--mcp-config="))
        .find(|json| json.contains("slack"))
        .expect("the connectors' config");
    let config: serde_json::Value = serde_json::from_str(config).unwrap();
    let slack = &config["mcpServers"]["slack"];
    assert_eq!(slack["type"], "stdio");
    assert_eq!(slack["command"], "/bin/tsumugi");
    let words: Vec<&str> = slack["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap())
        .collect();
    assert_eq!(
        words[..6],
        ["bot", "connector", "proxy", "b1", "slack", "slack"]
    );
    assert_eq!(
        slack["env"]["TSUMUGI_DELEGATION_TOKEN"],
        "${TSUMUGI_DELEGATION_TOKEN}"
    );
    assert!(
        all.contains("act as the user"),
        "its persona names the connectors: {all}"
    );
    assert!(!all.contains("Bearer"), "{all}");
    // Its calls may last as long as an approval can wait.
    assert!(
        launch
            .spawn
            .env
            .iter()
            .any(|(name, value)| name == "MCP_TOOL_TIMEOUT" && value == "900000"),
        "{:?}",
        launch.spawn.env
    );
}

#[test]
fn codex_as_a_bot_with_a_connector_is_given_a_local_proxy_that_keeps_its_credential() {
    let launch = resolve(
        &Settings::default(),
        with_connectors(Agent::Codex),
        Path::new("/bin/tsumugi"),
    )
    .unwrap();
    let args = &launch.spawn.args;
    let overrides: Vec<&String> = args
        .windows(2)
        .filter(|pair| pair[0] == "-c")
        .map(|pair| &pair[1])
        .collect();
    let find = |prefix: &str| {
        overrides
            .iter()
            .find(|arg| arg.starts_with(prefix))
            .unwrap_or_else(|| panic!("{prefix}: {overrides:?}"))
    };
    assert_eq!(
        find("mcp_servers.slack.command=").as_str(),
        r#"mcp_servers.slack.command="/bin/tsumugi""#
    );
    assert!(find("mcp_servers.slack.args=").contains(r#""proxy","b1","slack","slack""#));
    assert!(find("mcp_servers.slack.env_vars=").contains("TSUMUGI_DELEGATION_TOKEN"));
    assert_eq!(
        find("mcp_servers.slack.tool_timeout_sec=").as_str(),
        "mcp_servers.slack.tool_timeout_sec=900"
    );
    assert!(
        !overrides.iter().any(|arg| arg.contains("mcp.slack.com")),
        "{overrides:?}"
    );
    assert!(
        launch.spawn.args.join("\n").contains("act as the user"),
        "its persona names the connectors"
    );
    assert!(!args.join("\n").contains("Bearer"), "{args:?}");
}

#[test]
fn antigravity_as_a_bot_with_a_connector_is_told_of_it_and_given_no_flag_for_it() {
    let launch = resolve(
        &Settings::default(),
        with_connectors(Agent::Antigravity),
        Path::new("/bin/tsumugi"),
    )
    .unwrap();
    // Its plugin declares the proxies, which the work host says to serve it.
    let all = launch.spawn.args.join("\n");
    assert!(!all.contains("mcp.slack.com"), "{all}");
    assert!(!all.contains("bot connector proxy"), "{all}");
    assert!(all.contains("act as the user"), "{all}");
    assert!(!all.contains("tools are not available here"), "{all}");
}

#[test]
fn opencode_as_a_bot_with_a_connector_is_given_a_local_server_that_asks_for_the_token_itself() {
    let launch = resolve(
        &Settings::default(),
        with_connectors(Agent::OpenCode),
        Path::new("/bin/tsumugi"),
    )
    .unwrap();
    let all = launch.spawn.args.join("\n");
    assert!(!all.contains("Bearer"), "{all}");
    // The run's own configuration carries the server, as a command, and the
    // persona that names the connectors in a file.
    let config = opencode_config(&launch);
    let told = std::fs::read_to_string(config["instructions"][0].as_str().unwrap()).unwrap();
    assert!(told.contains("act as the user"), "{told}");
    let slack = &config["mcp"]["servers"]["slack"];
    assert_eq!(slack["type"], "local");
    let command: Vec<&str> = slack["command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part.as_str().unwrap())
        .collect();
    assert_eq!(
        &command[..6],
        ["/bin/tsumugi", "bot", "connector", "proxy", "b1", "slack"]
    );
    assert!(command.contains(&"--root"), "{command:?}");
}

#[test]
fn an_agent_that_cannot_take_a_connectors_server_is_launched_without_it_and_told_so() {
    let launch = resolve(
        &Settings::default(),
        with_connectors(Agent::Pi),
        Path::new("/bin/tsumugi"),
    )
    .unwrap();
    let all = launch.spawn.args.join("\n");
    assert!(!all.contains("mcp.slack.com"), "{all}");
    assert!(all.contains("tools are not available here"), "{all}");
}
