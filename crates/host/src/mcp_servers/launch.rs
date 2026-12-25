//! What a new session of an agent is started with to have the user's MCP
//! servers: for each one, a local server that is `tsumugi` running it by its
//! name (see [`super::run`]), so that no secret is in an argument, an
//! environment or a log. The arguments add to those a session already has for
//! Tsumugi's own server and a bot's connectors: each agent takes servers of
//! several flags or fragments together. Pi and Antigravity take no flag for
//! it: Pi is told them in the launch's environment, for the extension Tsumugi
//! loads to register, and Antigravity's plugin of Tsumugi's declares them.

use std::path::Path;

use serde_json::json;
use tsumugi_model::Agent;

use super::{ResolvedServer, ResolvedTransport, run};
use crate::connectors::{PATIENCE_SECONDS, TOOL_SECONDS};
use crate::delegation::launch::{CODEX_ENV_VARS, ROOT_ENV, TOKEN_ENV};

fn remote(server: &ResolvedServer) -> bool {
    matches!(server.transport, ResolvedTransport::Remote { .. })
}

fn inherited(server: &ResolvedServer) -> impl Iterator<Item = &str> {
    server
        .inherited
        .iter()
        .map(String::as_str)
        .filter(|name| run::can_inherit(name))
}

/// The arguments of `tsumugi` that run `server`, whose definitions `dir`
/// keeps. A remote server may ask the user to approve a call, so the program
/// is told how long it may wait, `patience` seconds.
fn wrapper_for(server: &ResolvedServer, dir: &Path, patience: u64) -> Vec<String> {
    run::args(&server.name, dir, remote(server).then_some(patience))
}

fn wrapper(server: &ResolvedServer, dir: &Path) -> Vec<String> {
    wrapper_for(server, dir, PATIENCE_SECONDS)
}

/// Whether the agent's own limit on a tool call has to be raised for these
/// servers: one of them is remote and so may wait for the user's approval.
pub(crate) fn longer_calls(servers: &[ResolvedServer]) -> bool {
    servers.iter().any(remote)
}

/// The arguments that give a session of `agent` the `servers`, each as a
/// local server that is `program` running it from `dir`. `delegated` is
/// whether the session is one of Tsumugi's, which a remote server's approvals
/// are asked through. None for an agent that takes no flag for it.
pub(crate) fn args(
    agent: Agent,
    program: &Path,
    dir: &Path,
    servers: &[ResolvedServer],
    delegated: bool,
) -> Vec<String> {
    if servers.is_empty() || !tsumugi_model::mcp::taken_by(agent) {
        return Vec::new();
    }
    match agent {
        Agent::Claude => claude(program, dir, servers, delegated),
        Agent::Codex => codex(program, dir, servers),
        Agent::OpenCode => opencode(program, dir, servers),
        _ => Vec::new(),
    }
}

/// What the launch of a Pi session tells its extension: the servers as a JSON
/// list of the arguments that run each by its name, which hold no secret, the
/// limit on a request a remote server's approval may need, and the variables
/// of this environment the server takes. None when there is none to give.
pub(crate) fn pi_env(dir: &Path, servers: &[ResolvedServer]) -> Option<(String, String)> {
    if servers.is_empty() {
        return None;
    }
    let list: Vec<_> = servers
        .iter()
        .map(|server| {
            let mut entry = json!({"name": server.name, "args": wrapper(server, dir)});
            if remote(server) {
                entry["remote"] = json!(true);
                entry["timeout"] = json!(TOOL_SECONDS);
            }
            if server.bots_only {
                entry["bots_only"] = json!(true);
            }
            let names: Vec<_> = inherited(server).collect();
            if !names.is_empty() {
                entry["inherit"] = json!(names);
            }
            entry
        })
        .collect();
    Some((
        tsumugi_agents::pi::SERVERS_ENV.to_owned(),
        serde_json::Value::from(list).to_string(),
    ))
}

/// The servers Tsumugi's plugin of Antigravity declares: each is run with the
/// patience of Antigravity's own limit on a tool call.
pub(crate) fn antigravity_servers(
    dir: &Path,
    servers: &[ResolvedServer],
) -> Vec<tsumugi_agents::antigravity::plugin::Kept> {
    servers
        .iter()
        .map(|server| tsumugi_agents::antigravity::plugin::Kept {
            name: server.name.clone(),
            args: wrapper_for(
                server,
                dir,
                u64::from(tsumugi_agents::antigravity::plugin::APPROVAL_SECONDS),
            ),
        })
        .collect()
}

fn claude(program: &Path, dir: &Path, servers: &[ResolvedServer], delegated: bool) -> Vec<String> {
    let mut entries = serde_json::Map::new();
    for server in servers {
        let mut entry = json!({
            "type": "stdio",
            "command": program,
            "args": wrapper(server, dir),
        });
        // Claude Code does not forward the session credential by default.
        if delegated && (remote(server) || server.bots_only) {
            entry["env"] = json!({
                TOKEN_ENV: format!("${{{TOKEN_ENV}}}"),
                ROOT_ENV: format!("${{{ROOT_ENV}}}"),
            });
        }
        entries.insert(server.name.clone(), entry);
    }
    // The `=` form keeps the variadic flag from taking what follows it.
    vec![format!("--mcp-config={}", json!({"mcpServers": entries}))]
}

fn codex(program: &Path, dir: &Path, servers: &[ResolvedServer]) -> Vec<String> {
    servers
        .iter()
        .flat_map(|server| {
            let name = &server.name;
            // Codex starts a server with an environment cut down to what it is
            // told to keep.
            let mut kept: Vec<&str> = match remote(server) || server.bots_only {
                true => CODEX_ENV_VARS.to_vec(),
                false => Vec::new(),
            };
            for variable in inherited(server) {
                if !kept.contains(&variable) {
                    kept.push(variable);
                }
            }
            let mut lines = vec![
                format!("mcp_servers.{name}.command={}", json!(program)),
                format!("mcp_servers.{name}.args={}", json!(wrapper(server, dir))),
            ];
            if !kept.is_empty() {
                lines.push(format!("mcp_servers.{name}.env_vars={}", json!(kept)));
            }
            if remote(server) {
                lines.push(format!(
                    "mcp_servers.{name}.tool_timeout_sec={TOOL_SECONDS}"
                ));
            }
            lines
        })
        .flat_map(|value| ["-c".to_owned(), value])
        .collect()
}

fn opencode(program: &Path, dir: &Path, servers: &[ResolvedServer]) -> Vec<String> {
    let entries: serde_json::Map<String, serde_json::Value> = servers
        .iter()
        .map(|server| {
            let mut command = vec![json!(program)];
            command.extend(
                wrapper(server, dir)
                    .into_iter()
                    .map(serde_json::Value::from),
            );
            (
                server.name.clone(),
                json!({"type": "local", "command": command, "codemode": false}),
            )
        })
        .collect();
    let mut config = json!({"mcp": {"servers": entries}});
    if longer_calls(servers) {
        config["experimental"] = json!({"mcp_timeout": TOOL_SECONDS * 1000});
    }
    tsumugi_agents::opencode::config_args(config)
}

#[cfg(test)]
mod tests;
