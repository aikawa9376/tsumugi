//! Tsumugi's plugin in Antigravity's global customization root,
//! `~/.gemini/config/plugins/tsumugi/`: its MCP server and the lifecycle
//! hooks that tell the work host which conversation a session holds and hand
//! the session the messages other sessions sent it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::integration::write_whole;

/// The events whose hooks Tsumugi's plugin runs.
pub const EVENTS: [&str; 3] = ["SessionStart", "PreInvocation", "Stop"];

/// How long a hook may run, in seconds: well under Antigravity's own limit,
/// as each one holds up the agent.
const TIMEOUT: u32 = 10;

/// The plugin's folder in the customization root under `home`.
pub fn dir(home: &Path) -> PathBuf {
    home.join(".gemini")
        .join("config")
        .join("plugins")
        .join("tsumugi")
}

/// The hooks, each run as `program mcp antigravity`.
fn hooks(program: &Path) -> Value {
    let command = format!("{} mcp antigravity", crate::shell_word(program));
    let handlers = json!([{"type": "command", "command": command, "timeout": TIMEOUT}]);
    let events: serde_json::Map<String, Value> = EVENTS
        .iter()
        .map(|event| ((*event).to_string(), handlers.clone()))
        .collect();
    json!({"tsumugi": events})
}

fn text(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("JSON");
    text.push('\n');
    text
}

/// How long a connector's proxy waits for the user's approval at most, in
/// seconds: Antigravity ends every MCP tool call after three minutes, and the
/// call must be answered before that.
pub const APPROVAL_SECONDS: u32 = 150;

/// A server the user keeps, as the plugin declares it: the arguments of
/// Tsumugi that run it by its name, which hold no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub name: String,
    pub args: Vec<String>,
}

/// The servers of the plugin: Tsumugi's own, a proxy for each server of the
/// connector catalog, and the servers the user keeps. A flag of one run cannot
/// give a session its bot's connectors, so every session is declared them
/// all, and a proxy serves only the session the work host says has its
/// connector, staying disconnected for any other. A kept server never takes the
/// name of one of these.
fn servers(program: &Path, kept: &[Kept]) -> Value {
    let mut servers = serde_json::Map::new();
    servers.insert(
        "tsumugi".into(),
        json!({"command": program, "args": ["mcp", "--antigravity"]}),
    );
    for server in tsumugi_model::connector::CATALOG
        .iter()
        .flat_map(|connector| connector.servers)
    {
        servers.insert(
            server.name.into(),
            json!({
                "command": program,
                "args": [
                    "bot", "connector", "proxy", "--session", server.name,
                    "--patience", APPROVAL_SECONDS.to_string(),
                ],
            }),
        );
    }
    for server in kept {
        servers
            .entry(server.name.clone())
            .or_insert_with(|| json!({"command": program, "args": server.args}));
    }
    json!({"mcpServers": servers})
}

/// Write the plugin naming `program` as Tsumugi's command and declaring the
/// `kept` servers, over what an earlier Tsumugi wrote there (a server no
/// longer kept is left out), and take the entry that Tsumugi once put in
/// the global `mcp_config.json` out, so that its server loads once. What is
/// already as it should be is not written again, and nothing else of the
/// user's customization is touched.
pub fn install(home: &Path, program: &Path, kept: &[Kept]) -> std::io::Result<()> {
    let dir = dir(home);
    std::fs::create_dir_all(&dir)?;
    write_whole(&dir.join("plugin.json"), &text(&json!({"name": "tsumugi"})))?;
    write_whole(&dir.join("mcp_config.json"), &text(&servers(program, kept)))?;
    write_whole(&dir.join("hooks.json"), &text(&hooks(program)))?;
    super::mcp::forget(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn the_plugin_carries_the_server_and_the_hooks_naming_the_tsumugi_that_wrote_it() {
        let home = tempfile::tempdir().unwrap();
        install(home.path(), Path::new("/My Apps/tsumugi"), &[]).unwrap();
        let dir = dir(home.path());
        assert_eq!(read(&dir.join("plugin.json")), json!({"name": "tsumugi"}));
        assert_eq!(
            read(&dir.join("mcp_config.json"))["mcpServers"]["tsumugi"],
            json!({"command": "/My Apps/tsumugi", "args": ["mcp", "--antigravity"]})
        );
        let hooks = read(&dir.join("hooks.json"));
        for event in ["SessionStart", "PreInvocation", "Stop"] {
            assert_eq!(
                hooks["tsumugi"][event],
                json!([{
                    "type": "command",
                    "command": "'/My Apps/tsumugi' mcp antigravity",
                    "timeout": 10
                }]),
                "{event}"
            );
        }
        assert_eq!(hooks["tsumugi"].as_object().unwrap().len(), 3);
    }

    #[test]
    fn the_plugin_declares_a_proxy_for_each_server_of_the_connector_catalog_and_no_token() {
        let home = tempfile::tempdir().unwrap();
        install(home.path(), Path::new("/bin/tsumugi"), &[]).unwrap();
        let config = read(&dir(home.path()).join("mcp_config.json"));
        let servers = config["mcpServers"].as_object().unwrap();
        let catalog: Vec<_> = tsumugi_model::connector::CATALOG
            .iter()
            .flat_map(|connector| connector.servers)
            .collect();
        assert_eq!(servers.len(), catalog.len() + 1, "and Tsumugi's own");
        for server in catalog {
            assert_eq!(
                servers[server.name],
                json!({
                    "command": "/bin/tsumugi",
                    "args": [
                        "bot", "connector", "proxy", "--session", server.name,
                        "--patience", "150"
                    ],
                }),
                "{}",
                server.name
            );
        }
        // Nothing names a bot or carries a credential: every session is
        // declared the same, and the work host says which one is served.
        assert!(!config.to_string().contains("https://"));
    }

    fn kept(name: &str) -> Kept {
        Kept {
            name: name.into(),
            args: [
                "mcp-server",
                "run",
                name,
                "--root",
                "/data/mcp",
                "--patience",
                "150",
            ]
            .map(String::from)
            .to_vec(),
        }
    }

    #[test]
    fn the_servers_the_user_keeps_are_declared_as_tsumugi_running_each_by_its_name() {
        let home = tempfile::tempdir().unwrap();
        install(
            home.path(),
            Path::new("/bin/tsumugi"),
            &[kept("files"), kept("api")],
        )
        .unwrap();
        let config = read(&dir(home.path()).join("mcp_config.json"));
        for name in ["files", "api"] {
            assert_eq!(
                config["mcpServers"][name],
                json!({
                    "command": "/bin/tsumugi",
                    "args": ["mcp-server", "run", name, "--root", "/data/mcp", "--patience", "150"],
                }),
                "{name}"
            );
        }
        // The plugin's own servers stay as they were, and are not the user's.
        assert_eq!(
            config["mcpServers"]["tsumugi"],
            json!({"command": "/bin/tsumugi", "args": ["mcp", "--antigravity"]})
        );
    }

    #[test]
    fn a_kept_server_never_replaces_tsumugi_s_own_or_a_connector_s() {
        let home = tempfile::tempdir().unwrap();
        let connector = tsumugi_model::connector::CATALOG[0].servers[0].name;
        install(
            home.path(),
            Path::new("/bin/tsumugi"),
            &[kept("tsumugi"), kept(connector)],
        )
        .unwrap();
        let config = read(&dir(home.path()).join("mcp_config.json"));
        assert_eq!(
            config["mcpServers"]["tsumugi"]["args"],
            json!(["mcp", "--antigravity"])
        );
        assert_eq!(
            config["mcpServers"][connector]["args"],
            json!([
                "bot",
                "connector",
                "proxy",
                "--session",
                connector,
                "--patience",
                "150"
            ])
        );
    }

    #[test]
    fn a_server_no_longer_kept_is_taken_out_and_the_rest_left_as_it_was() {
        let home = tempfile::tempdir().unwrap();
        install(
            home.path(),
            Path::new("/bin/tsumugi"),
            &[kept("files"), kept("api")],
        )
        .unwrap();
        install(home.path(), Path::new("/bin/tsumugi"), &[kept("api")]).unwrap();
        let servers = read(&dir(home.path()).join("mcp_config.json"));
        assert!(servers["mcpServers"]["files"].is_null());
        assert!(!servers["mcpServers"]["api"].is_null());
        install(home.path(), Path::new("/bin/tsumugi"), &[]).unwrap();
        let servers = read(&dir(home.path()).join("mcp_config.json"));
        assert!(servers["mcpServers"]["api"].is_null());
        assert_eq!(
            servers["mcpServers"].as_object().unwrap().len(),
            tsumugi_model::connector::CATALOG
                .iter()
                .flat_map(|c| c.servers)
                .count()
                + 1
        );
    }

    #[test]
    fn the_user_s_own_files_are_not_touched_when_servers_are_kept() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".gemini").join("config");
        std::fs::create_dir_all(&config).unwrap();
        let theirs = r#"{"mcpServers": {"files": {"url": "https://example.test/mcp"}}}"#;
        std::fs::write(config.join("mcp_config.json"), theirs).unwrap();
        install(home.path(), Path::new("/bin/tsumugi"), &[kept("files")]).unwrap();
        assert_eq!(
            std::fs::read_to_string(config.join("mcp_config.json")).unwrap(),
            theirs
        );
    }

    #[test]
    fn a_second_tsumugi_takes_the_plugin_over_and_the_same_one_leaves_it_alone() {
        let home = tempfile::tempdir().unwrap();
        install(home.path(), Path::new("/bin/old"), &[]).unwrap();
        let hooks = dir(home.path()).join("hooks.json");
        let before = std::fs::metadata(&hooks).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        install(home.path(), Path::new("/bin/old"), &[]).unwrap();
        assert_eq!(
            std::fs::metadata(&hooks).unwrap().modified().unwrap(),
            before
        );
        install(home.path(), Path::new("/bin/new"), &[]).unwrap();
        assert_eq!(
            read(&hooks)["tsumugi"]["Stop"][0]["command"],
            "/bin/new mcp antigravity"
        );
        assert_eq!(
            read(&dir(home.path()).join("mcp_config.json"))["mcpServers"]["tsumugi"]["command"],
            "/bin/new"
        );
    }

    #[test]
    fn nothing_of_the_user_s_customization_is_touched_but_tsumugi_s_old_server_entry() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".gemini").join("config");
        std::fs::create_dir_all(config.join("plugins/mine")).unwrap();
        std::fs::write(config.join("plugins/mine/plugin.json"), "{}").unwrap();
        std::fs::write(config.join("hooks.json"), r#"{"mine": {}}"#).unwrap();
        std::fs::write(
            config.join("mcp_config.json"),
            r#"{"mcpServers": {"github": {"url": "https://example.test/mcp"},
                "tsumugi": {"command": "/old/tsumugi", "args": ["mcp"]}}}"#,
        )
        .unwrap();
        install(home.path(), Path::new("/bin/tsumugi"), &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(config.join("plugins/mine/plugin.json")).unwrap(),
            "{}"
        );
        assert_eq!(
            std::fs::read_to_string(config.join("hooks.json")).unwrap(),
            r#"{"mine": {}}"#
        );
        assert_eq!(
            read(&config.join("mcp_config.json")),
            json!({"mcpServers": {"github": {"url": "https://example.test/mcp"}}})
        );
    }

    #[test]
    fn a_global_file_that_is_not_json_does_not_keep_the_plugin_from_being_written() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".gemini").join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("mcp_config.json"), "{ // comment\n}").unwrap();
        install(home.path(), Path::new("/bin/tsumugi"), &[]).unwrap();
        assert!(dir(home.path()).join("hooks.json").is_file());
        assert_eq!(
            std::fs::read_to_string(config.join("mcp_config.json")).unwrap(),
            "{ // comment\n}"
        );
    }
}
