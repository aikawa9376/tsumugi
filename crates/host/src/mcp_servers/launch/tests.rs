use std::path::PathBuf;

use crate::settings::Settings;
use serde_json::Value;

use super::*;
use crate::delegation::launch::Delegation;
use crate::execution::{BotConnectors, StartRequest, resolve_with};

const SECRET: &str = "SENTINEL-s3cr3t-VALUE";
const DIR: &str = "/data/mcp";

fn files() -> ResolvedServer {
    ResolvedServer {
        id: "a".into(),
        name: "files".into(),
        transport: ResolvedTransport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), SECRET.into()],
            env: vec![("API_KEY".into(), SECRET.into())],
        },
        inherited: vec!["HOME_TOKEN".into()],
        bots_only: false,
    }
}

fn api() -> ResolvedServer {
    ResolvedServer {
        id: "a".into(),
        name: "api".into(),
        transport: ResolvedTransport::Remote {
            url: "https://example.com/mcp".into(),
            headers: vec![("Authorization".into(), SECRET.into())],
        },
        inherited: vec![],
        bots_only: false,
    }
}

fn program() -> PathBuf {
    "/bin/tsumugi".into()
}

fn given(agent: Agent, servers: &[ResolvedServer], delegated: bool) -> Vec<String> {
    args(agent, &program(), Path::new(DIR), servers, delegated)
}

fn words(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap())
        .collect()
}

#[test]
fn claude_is_given_one_config_of_local_servers_that_hold_no_secret() {
    let launch = given(Agent::Claude, &[files(), api()], true);
    assert_eq!(launch.len(), 1);
    let json = launch[0].strip_prefix("--mcp-config=").unwrap();
    assert!(!launch[0].contains(SECRET), "{launch:?}");
    let config: Value = serde_json::from_str(json).unwrap();
    let files = &config["mcpServers"]["files"];
    assert_eq!(files["type"], "stdio");
    assert_eq!(files["command"], "/bin/tsumugi");
    assert_eq!(
        words(&files["args"]),
        ["mcp-server", "run", "files", "--root", DIR]
    );
    assert!(files.get("env").is_none(), "a command needs no credential");
    let remote = &config["mcpServers"]["api"];
    assert_eq!(
        words(&remote["args"]),
        [
            "mcp-server",
            "run",
            "api",
            "--root",
            DIR,
            "--patience",
            "840"
        ]
    );
    assert_eq!(remote["env"][TOKEN_ENV], format!("${{{TOKEN_ENV}}}"));
    // A session of no one's has no credential to pass on.
    let launch = given(Agent::Claude, &[api()], false);
    let config: Value =
        serde_json::from_str(launch[0].strip_prefix("--mcp-config=").unwrap()).unwrap();
    assert!(config["mcpServers"]["api"].get("env").is_none());
}

#[test]
fn codex_is_given_each_server_as_a_command_with_the_variables_it_keeps() {
    let launch = given(Agent::Codex, &[files(), api()], true);
    assert!(!launch.join("\n").contains(SECRET), "{launch:?}");
    assert!(launch.chunks(2).all(|pair| pair[0] == "-c"));
    let find = |prefix: &str| {
        launch
            .iter()
            .find(|arg| arg.starts_with(prefix))
            .unwrap_or_else(|| panic!("{prefix}: {launch:?}"))
            .clone()
    };
    assert_eq!(
        find("mcp_servers.files.command="),
        r#"mcp_servers.files.command="/bin/tsumugi""#
    );
    assert_eq!(
        find("mcp_servers.files.args="),
        r#"mcp_servers.files.args=["mcp-server","run","files","--root","/data/mcp"]"#
    );
    // Only what the definition inherits is kept for a command.
    assert_eq!(
        find("mcp_servers.files.env_vars="),
        r#"mcp_servers.files.env_vars=["HOME_TOKEN"]"#
    );
    assert!(
        !launch
            .iter()
            .any(|a| a.starts_with("mcp_servers.files.tool_timeout_sec"))
    );
    // A remote server's approvals are asked with the session's credential, for
    // as long as the user may take.
    assert!(find("mcp_servers.api.env_vars=").contains(TOKEN_ENV));
    assert_eq!(
        find("mcp_servers.api.tool_timeout_sec="),
        "mcp_servers.api.tool_timeout_sec=900"
    );
    assert!(find("mcp_servers.api.args=").contains(r#""--patience","840""#));
}

#[test]
fn opencode_is_given_a_fragment_with_a_longer_limit_only_for_a_remote_server() {
    let launch = given(Agent::OpenCode, &[files()], true);
    assert_eq!(launch.len(), 2);
    assert!(!launch.join("\n").contains(SECRET));
    let config: Value = serde_json::from_str(&launch[1]).unwrap();
    let files = &config["mcp"]["servers"]["files"];
    assert_eq!(files["type"], "local");
    assert_eq!(
        words(&files["command"]),
        ["/bin/tsumugi", "mcp-server", "run", "files", "--root", DIR]
    );
    assert!(config.get("experimental").is_none());
    let launch = given(Agent::OpenCode, &[files_and_api()].concat(), true);
    let config: Value = serde_json::from_str(&launch[1]).unwrap();
    assert_eq!(config["experimental"]["mcp_timeout"], 900_000);
    assert!(config["mcp"]["servers"]["api"].is_object());
}

fn files_and_api() -> Vec<ResolvedServer> {
    vec![files(), api()]
}

#[test]
fn nothing_is_given_when_there_is_no_server_or_the_agent_takes_none() {
    for agent in Agent::ALL {
        assert!(given(agent, &[], true).is_empty(), "{agent:?}");
        if !tsumugi_model::mcp::taken_by(agent) {
            assert!(given(agent, &files_and_api(), true).is_empty(), "{agent:?}");
        }
    }
    assert!(!longer_calls(&[files()]));
    assert!(longer_calls(&[files(), api()]));
}

fn request(agent: Agent) -> StartRequest {
    let mut request = StartRequest {
        agent,
        name: "work".into(),
        cwd: "/repo".into(),
        prompt: "Go".into(),
        ..Default::default()
    };
    request.delegation = Some(Delegation::new(
        tsumugi_model::SessionId::new(),
        None,
        "/private/delegation".into(),
        "test-secret-token".into(),
    ));
    request.connectors = Some(BotConnectors {
        bot: "b1".into(),
        ids: vec!["slack".into()],
    });
    request
}

fn launched(agent: Agent, servers: Vec<ResolvedServer>) -> crate::execution::ResolvedLaunch {
    resolve_with(
        &Settings::default(),
        request(agent),
        Path::new("/bin/tsumugi"),
        &move |_, _| servers.clone(),
    )
    .unwrap()
}

#[test]
fn claude_with_tsumugis_server_a_connector_and_the_users_servers_is_given_all_three() {
    let launch = launched(Agent::Claude, files_and_api());
    let mut names = Vec::new();
    for arg in &launch.spawn.args {
        if let Some(json) = arg.strip_prefix("--mcp-config=") {
            let config: Value = serde_json::from_str(json).unwrap();
            names.extend(config["mcpServers"].as_object().unwrap().keys().cloned());
        }
    }
    let delegation = launch
        .spawn
        .args
        .windows(2)
        .find(|pair| pair[0] == "--mcp-config" && pair[1].contains("mcpServers"))
        .expect("tsumugi's own server");
    let config: Value = serde_json::from_str(&delegation[1]).unwrap();
    names.extend(config["mcpServers"].as_object().unwrap().keys().cloned());
    names.sort();
    assert_eq!(names, ["api", "files", "slack", "tsumugi"]);
    assert!(!launch.spawn.args.join("\n").contains(SECRET));
    assert!(
        launch
            .spawn
            .env
            .iter()
            .any(|(name, value)| name == "MCP_TOOL_TIMEOUT" && value == "900000")
    );
}

#[test]
fn claude_keeps_its_own_limit_on_a_call_when_only_commands_are_given() {
    let mut plain = request(Agent::Claude);
    plain.connectors = None;
    let launch = resolve_with(
        &Settings::default(),
        plain,
        Path::new("/bin/tsumugi"),
        &|_, _| vec![files()],
    )
    .unwrap();
    assert!(
        !launch
            .spawn
            .env
            .iter()
            .any(|(name, _)| name == "MCP_TOOL_TIMEOUT"),
        "{:?}",
        launch.spawn.env
    );
    assert!(
        launch
            .spawn
            .args
            .iter()
            .any(|arg| arg.starts_with("--mcp-config={") && arg.contains("\"files\""))
    );
}

#[test]
fn codex_with_tsumugis_server_a_connector_and_the_users_servers_sets_each_once() {
    let launch = launched(Agent::Codex, files_and_api());
    let sets: Vec<&str> = launch
        .spawn
        .args
        .windows(2)
        .filter(|pair| pair[0] == "-c")
        .filter_map(|pair| pair[1].strip_prefix("mcp_servers."))
        .filter_map(|rest| rest.split_once('=').map(|(key, _)| key))
        .collect();
    for server in ["tsumugi", "slack", "files", "api"] {
        assert!(
            sets.contains(&format!("{server}.command").as_str()),
            "{server}: {sets:?}"
        );
    }
    let mut unique = sets.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), sets.len(), "a key is set twice: {sets:?}");
    assert!(!launch.spawn.args.join("\n").contains(SECRET));
}

#[test]
fn opencode_with_tsumugis_server_a_connector_and_the_users_servers_merges_them() {
    let launch = launched(Agent::OpenCode, files_and_api());
    let (_, content) = launch
        .spawn
        .env
        .iter()
        .find(|(name, _)| name == "OPENCODE_CONFIG_CONTENT")
        .expect("configuration for the run");
    let config: Value = serde_json::from_str(content).unwrap();
    let mut names: Vec<&str> = config["mcp"]["servers"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    names.sort();
    assert_eq!(names, ["api", "files", "slack", "tsumugi"]);
    assert_eq!(config["experimental"]["mcp_timeout"], 900_000);
    assert!(!content.contains(SECRET));
}

#[test]
fn an_agent_that_takes_none_is_started_without_them() {
    for agent in [Agent::Cursor, Agent::Generic] {
        let launch = resolve_with(
            &Settings::default(),
            StartRequest {
                agent,
                name: "work".into(),
                cwd: "/repo".into(),
                prompt: "Go".into(),
                ..Default::default()
            },
            Path::new("/bin/tsumugi"),
            &|agent, _| {
                if tsumugi_model::mcp::taken_by(agent) {
                    vec![files()]
                } else {
                    // Whatever asked would be ignored: the launch does not ask.
                    vec![api()]
                }
            },
        );
        // Some of these have no program here; what matters is no server is in
        // a launch that is made.
        if let Ok(launch) = launch {
            assert!(
                !launch.spawn.args.join("\n").contains("mcp-server"),
                "{agent:?}"
            );
        }
    }
}

#[test]
fn only_the_bot_a_server_is_on_for_is_launched_with_it_and_a_run_with_none() {
    use crate::mcp_servers::fixture::{self, new_dir, save_confirmed};
    let dir = new_dir();
    let mut server = fixture::stdio("s1", "selected", true);
    server.scope = Some(tsumugi_model::mcp::McpScope::Bots);
    save_confirmed(dir.path(), vec![fixture::edit(server, Some(SECRET))]);
    let kept = |agent, granted: &[String]| {
        crate::mcp_servers::enabled_in(dir.path(), agent, &|_| None, &|s| s.given_to(granted))
    };
    for agent in [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Pi] {
        for (granted, confined, given) in [
            (vec![], false, false),
            (vec!["s1".to_owned()], false, true),
            (vec!["s1".to_owned()], true, false),
        ] {
            let mut asked = request(agent);
            asked.connectors = None;
            asked.mcp_servers = granted;
            asked.confined = confined;
            let Ok(launch) = resolve_with(
                &Settings::default(),
                asked,
                Path::new("/bin/tsumugi"),
                &kept,
            ) else {
                continue;
            };
            let mut said = launch.spawn.args.join("\n");
            for (_, value) in &launch.spawn.env {
                said.push_str(value);
            }
            assert_eq!(said.contains("selected"), given, "{agent:?} {confined}");
        }
    }
}

fn pi_list(servers: &[ResolvedServer]) -> (String, Vec<Value>) {
    let (name, value) = pi_env(Path::new(DIR), servers).expect("a list");
    (name, serde_json::from_str(&value).unwrap())
}

#[test]
fn pi_is_told_each_server_by_the_arguments_that_run_it_with_no_secret() {
    let (name, list) = pi_list(&files_and_api());
    assert_eq!(name, "TSUMUGI_PI_MCP_SERVERS");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["name"], "files");
    assert_eq!(
        words(&list[0]["args"]),
        ["mcp-server", "run", "files", "--root", DIR]
    );
    assert_eq!(list[0]["inherit"], serde_json::json!(["HOME_TOKEN"]));
    assert!(list[0]["remote"].is_null() && list[0]["timeout"].is_null());
    assert_eq!(list[1]["name"], "api");
    assert_eq!(
        words(&list[1]["args"]),
        [
            "mcp-server",
            "run",
            "api",
            "--root",
            DIR,
            "--patience",
            "840"
        ]
    );
    assert_eq!(list[1]["remote"], true);
    assert_eq!(list[1]["timeout"], 900);
    let (_, text) = pi_env(Path::new(DIR), &files_and_api()).unwrap();
    assert!(!text.contains(SECRET), "{text}");
    assert!(pi_env(Path::new(DIR), &[]).is_none());
}

#[test]
fn a_pi_launch_carries_them_in_its_environment_beside_tsumugis_own() {
    let launch = launched(Agent::Pi, files_and_api());
    let (_, value) = launch
        .spawn
        .env
        .iter()
        .find(|(name, _)| name == "TSUMUGI_PI_MCP_SERVERS")
        .expect("the servers are named in the launch");
    let list: Vec<Value> = serde_json::from_str(value).unwrap();
    let names: Vec<_> = list.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["files", "api"]);
    assert!(!value.contains(SECRET));
    assert!(!launch.spawn.args.join("\n").contains(SECRET));
    // Pi takes no flag for a server: the extension registers them.
    assert!(!launch.spawn.args.join("\n").contains("mcp-server"));
}

#[test]
fn a_pi_launch_with_no_server_names_none() {
    let launch = launched(Agent::Pi, vec![]);
    assert!(
        !launch
            .spawn
            .env
            .iter()
            .any(|(name, _)| name == "TSUMUGI_PI_MCP_SERVERS")
    );
}

#[test]
fn antigravity_s_plugin_runs_each_server_waiting_for_an_approval_no_longer_than_its_limit_allows() {
    let kept = antigravity_servers(Path::new(DIR), &files_and_api());
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].name, "files");
    assert_eq!(kept[0].args, ["mcp-server", "run", "files", "--root", DIR]);
    assert_eq!(kept[1].name, "api");
    assert_eq!(
        kept[1].args,
        [
            "mcp-server",
            "run",
            "api",
            "--root",
            DIR,
            "--patience",
            "150"
        ]
    );
    assert!(!format!("{kept:?}").contains(SECRET));
}

#[test]
fn an_antigravity_launch_is_given_no_flag_for_them() {
    let launch = launched(Agent::Antigravity, files_and_api());
    assert!(!launch.spawn.args.join("\n").contains("mcp-server"));
    assert!(!format!("{:?}", launch.spawn.env).contains("mcp-server"));
}

#[test]
fn a_bound_session_starts_without_credentials_or_servers() {
    for agent in [
        Agent::Claude,
        Agent::Codex,
        Agent::OpenCode,
        Agent::Pi,
        Agent::Antigravity,
    ] {
        let mut bound = request(agent);
        bound.confined = true;
        bound.env = vec![("GH_TOKEN".into(), "real".into())];
        let Ok(launch) = resolve_with(
            &Settings::default(),
            bound,
            Path::new("/bin/tsumugi"),
            &|_, _| files_and_api(),
        ) else {
            continue;
        };
        let given = format!("{:?} {:?}", launch.spawn.args, launch.spawn.env);
        for server in ["slack", "\"files\"", "mcp-server"] {
            assert!(!given.contains(server), "{agent:?}: {given}");
        }
        assert_eq!(
            launch
                .spawn
                .args
                .iter()
                .any(|arg| arg == "--strict-mcp-config"),
            agent == Agent::Claude
        );
        let set = |wanted: &str| {
            let values: Vec<_> = launch
                .spawn
                .env
                .iter()
                .filter(|(name, _)| name == wanted)
                .map(|(_, value)| value.as_str())
                .collect();
            values.join(",")
        };
        assert_eq!(set("TSUMUGI_CONFINED"), "1");
        assert_eq!(set("GH_TOKEN"), "none");
        assert_eq!(set("GIT_ALLOW_PROTOCOL"), "file");
    }
}

#[test]
fn only_a_bot_restricted_command_needs_the_session_credential() {
    for bots_only in [true, false] {
        let mut server = files();
        server.bots_only = bots_only;
        server
            .inherited
            .extend([TOKEN_ENV.into(), ROOT_ENV.into(), "XDG_STATE_HOME".into()]);
        let servers = &[server];
        let launch = given(Agent::Claude, servers, true);
        let config: Value =
            serde_json::from_str(launch[0].strip_prefix("--mcp-config=").unwrap()).unwrap();
        let env = &config["mcpServers"]["files"]["env"];
        if bots_only {
            for name in [TOKEN_ENV, ROOT_ENV] {
                assert_eq!(env[name], format!("${{{name}}}"));
            }
        } else {
            assert!(env.is_null());
        }

        let launch = given(Agent::Codex, servers, true);
        let vars = launch
            .iter()
            .find_map(|arg| arg.strip_prefix("mcp_servers.files.env_vars="))
            .unwrap();
        let vars: Value = serde_json::from_str(vars).unwrap();
        let mut expected = vec!["HOME_TOKEN", "XDG_STATE_HOME"];
        if bots_only {
            expected.extend(CODEX_ENV_VARS);
            expected.sort_unstable();
            expected.dedup();
        }
        let mut actual = words(&vars);
        actual.sort_unstable();
        assert_eq!(actual, expected);
        assert!(!launch.iter().any(|arg| arg.contains("tool_timeout_sec")));

        let (_, entries) = pi_list(servers);
        assert_eq!(
            entries[0].get("bots_only").and_then(Value::as_bool),
            bots_only.then_some(true)
        );
        assert_eq!(
            words(&entries[0]["inherit"]),
            ["HOME_TOKEN", "XDG_STATE_HOME"]
        );
        assert!(entries[0]["timeout"].is_null());
    }
}

#[test]
fn a_command_cannot_inherit_the_session_credential_by_name() {
    let env = [
        (TOKEN_ENV.into(), SECRET.into()),
        (ROOT_ENV.into(), DIR.into()),
    ];
    let command = run::command_for("files", &[], &env, []);
    assert_eq!(command.get_envs().count(), 0);
}
