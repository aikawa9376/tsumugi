//! The MCP servers the user's other tools already have, found by reading
//! their files: Claude Code's, Codex's, Cursor's, OpenCode's and Antigravity's
//! of the user, and those a repository carries. Nothing is written, and no
//! value is read into the answer: a header or a variable is a name, an
//! address has no credentials or query, and an argument that looks like a
//! secret is hidden.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tsumugi_protocol::{Answer, DiscoveredMcpServer, McpDiscoveryProblem, McpSource, McpTarget};

use crate::watch::Watched;

/// The most a file may hold; a larger one is named, not read.
const FILE_MAX: u64 = 16 * 1024 * 1024;
/// The most repositories looked into.
const REPOSITORIES_MAX: usize = 200;
/// The most servers an answer lists.
const FOUND_MAX: usize = 500;

/// Where to look.
#[derive(Debug, Default)]
pub(crate) struct Search {
    /// Files like `~/.claude.json`: the user's servers and, per project, theirs.
    pub claude: Vec<PathBuf>,
    /// `config.toml` files of Codex.
    pub codex: Vec<PathBuf>,
    /// `mcp.json` files of Cursor.
    pub cursor: Vec<PathBuf>,
    /// OpenCode's `opencode.json` and `opencode.jsonc` of the user.
    pub opencode: Vec<PathBuf>,
    /// Antigravity's `mcp_config.json`.
    pub antigravity: Vec<PathBuf>,
    /// The repositories whose own files are read.
    pub repositories: Vec<PathBuf>,
    /// Whether more repositories are known than are listed.
    pub repositories_cut: bool,
    /// The names of the servers Tsumugi keeps.
    pub kept: BTreeSet<String>,
}

/// What the search found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub servers: Vec<DiscoveredMcpServer>,
    pub problems: Vec<McpDiscoveryProblem>,
    pub truncated: bool,
}

/// A server as a file says it, before it is placed.
#[derive(Debug, PartialEq, Eq)]
struct Raw {
    name: String,
    target: McpTarget,
    entries: Vec<String>,
    enabled: Option<bool>,
}

/// Why a file gives no servers.
type Trouble = String;

fn text_of(path: &Path, follow_links: bool) -> Result<Option<String>, Trouble> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("It cannot be read".into()),
    };
    if meta.is_symlink() && !follow_links {
        return Err("A link in a repository is not followed".into());
    }
    let file = std::fs::File::open(path).map_err(|_| Trouble::from("It cannot be read"))?;
    let meta = file
        .metadata()
        .map_err(|_| Trouble::from("It cannot be read"))?;
    if !meta.is_file() {
        return Err("It is not a file".into());
    }
    let mut bytes = Vec::new();
    file.take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Trouble::from("It cannot be read"))?;
    if bytes.len() as u64 > FILE_MAX {
        return Err("It is too large to read".into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "It is not text".into())
}

/// `text` as JSON, comments and trailing commas allowed, as the files of
/// OpenCode and editors may have them.
pub(crate) fn json_of(text: &str) -> Result<Value, Trouble> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&without_comments(text)))
        .map_err(|_| "It is not valid JSON".into())
}

/// `text` without `//` and `/* */` comments and the commas that precede a
/// closing bracket, none of which is touched inside a string.
fn without_comments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut in_string) = (0, false);
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            match c {
                '\\' if i + 1 < chars.len() => {
                    out.push(chars[i + 1]);
                    i += 1;
                }
                '"' => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        } else if c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(next, Some('}' | ']')) {
                out.push(c);
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// `url` without credentials, query and fragment.
fn address(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (format!("{scheme}://"), rest),
        None => (String::new(), url),
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let authority = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}{authority}{path}")
}

/// Whether a flag or a header says what follows it is a secret.
fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "passwd",
        "auth",
        "bearer",
        "cookie",
        "credential",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// The command line as the file has it, with what looks like a secret in it
/// hidden: the value of a flag named like one, and an address's credentials.
fn command_line(command: &str, args: &[String]) -> String {
    let mut shown = Vec::new();
    let mut hide_next = false;
    for arg in args {
        let word = if hide_next {
            hide_next = false;
            "<hidden>".to_owned()
        } else if let Some((flag, _)) = arg.split_once('=')
            && flag.starts_with('-')
            && secret_name(flag)
        {
            format!("{flag}=<hidden>")
        } else if arg.starts_with('-') && secret_name(arg) {
            hide_next = true;
            arg.clone()
        } else if arg.contains("://") {
            address(arg)
        } else if arg.to_ascii_lowercase().contains("bearer ")
            || arg.to_ascii_lowercase().starts_with("authorization:")
        {
            "<hidden>".to_owned()
        } else {
            arg.clone()
        };
        shown.push(word);
    }
    let command = if command.contains("://") {
        address(command)
    } else {
        command.to_owned()
    };
    tsumugi_model::mcp::command_line(&command, &shown)
}

/// Whether a server is Tsumugi's own entry in another tool's file: the one it
/// registers, or what runs its wrapper.
fn own(name: &str, command: &str, args: &[String]) -> bool {
    let program = Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    name == tsumugi_model::mcp::OWN_SERVER
        || (matches!(program, "tsumugi" | "tsumugi.exe")
            && matches!(
                args.first().map(String::as_str),
                Some("mcp" | "mcp-server" | "bot")
            ))
}

fn names_of(value: &Value) -> Vec<String> {
    match value {
        Value::Object(map) => map.keys().cloned().collect(),
        Value::Array(list) => list
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A server of the JSON files of Claude Code, Cursor and Antigravity.
fn json_server(name: &str, entry: &Value) -> Option<Raw> {
    let object = entry.as_object()?;
    let url = ["url", "serverUrl", "httpUrl"]
        .iter()
        .find_map(|key| object.get(*key).and_then(Value::as_str));
    let enabled = match (object.get("disabled"), object.get("enabled")) {
        (Some(Value::Bool(disabled)), _) => Some(!disabled),
        (_, Some(Value::Bool(enabled))) => Some(*enabled),
        _ => None,
    };
    if let Some(url) = url {
        return Some(Raw {
            name: name.to_owned(),
            target: McpTarget::Remote { url: address(url) },
            entries: names_of(object.get("headers").unwrap_or(&Value::Null)),
            enabled,
        });
    }
    let command = object.get("command")?.as_str()?;
    let args = strings(object.get("args").unwrap_or(&Value::Null));
    if own(name, command, &args) {
        return None;
    }
    Some(Raw {
        name: name.to_owned(),
        target: McpTarget::Stdio {
            command_line: command_line(command, &args),
        },
        entries: names_of(object.get("env").unwrap_or(&Value::Null)),
        enabled,
    })
}

/// The servers of an object of servers by name.
fn json_servers(servers: &Value) -> Vec<Raw> {
    servers
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| *name != tsumugi_model::mcp::OWN_SERVER)
        .filter_map(|(name, entry)| json_server(name, entry))
        .collect()
}

/// The servers of OpenCode's `mcp`, each a `local` command or a `remote`
/// address.
fn opencode_servers(mcp: &Value) -> Vec<Raw> {
    let Some(map) = mcp.as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, entry) in map {
        if name == tsumugi_model::mcp::OWN_SERVER {
            continue;
        }
        let Some(object) = entry.as_object() else {
            continue;
        };
        // What Tsumugi's own launch calls the group.
        if name == "servers" && !object.contains_key("type") && !object.contains_key("command") {
            out.extend(opencode_servers(entry));
            continue;
        }
        let enabled = object.get("enabled").and_then(Value::as_bool);
        if let Some(url) = object.get("url").and_then(Value::as_str) {
            out.push(Raw {
                name: name.clone(),
                target: McpTarget::Remote { url: address(url) },
                entries: names_of(object.get("headers").unwrap_or(&Value::Null)),
                enabled,
            });
            continue;
        }
        let words = strings(object.get("command").unwrap_or(&Value::Null));
        let Some((command, args)) = words.split_first() else {
            continue;
        };
        if own(name, command, args) {
            continue;
        }
        out.push(Raw {
            name: name.clone(),
            target: McpTarget::Stdio {
                command_line: command_line(command, args),
            },
            entries: names_of(object.get("environment").unwrap_or(&Value::Null)),
            enabled,
        });
    }
    out
}

/// The servers of Codex's `[mcp_servers.<name>]` tables.
fn codex_servers(text: &str) -> Result<Vec<Raw>, Trouble> {
    let table: toml::Table = text
        .parse()
        .map_err(|_| Trouble::from("It is not valid TOML"))?;
    let mut out = Vec::new();
    for (name, entry) in table
        .get("mcp_servers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        let Some(entry) = entry.as_table() else {
            continue;
        };
        let keys = |key: &str| -> Vec<String> {
            match entry.get(key) {
                Some(toml::Value::Table(table)) => table.keys().cloned().collect(),
                Some(toml::Value::Array(list)) => list
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            }
        };
        let enabled = entry.get("enabled").and_then(toml::Value::as_bool);
        if let Some(url) = entry.get("url").and_then(toml::Value::as_str) {
            let mut entries = keys("http_headers");
            entries.extend(keys("env_http_headers"));
            if entry.contains_key("bearer_token_env_var") {
                entries.push("Authorization".into());
            }
            out.push(Raw {
                name: name.clone(),
                target: McpTarget::Remote { url: address(url) },
                entries,
                enabled,
            });
            continue;
        }
        let Some(command) = entry.get("command").and_then(toml::Value::as_str) else {
            continue;
        };
        let args: Vec<String> = entry
            .get("args")
            .and_then(toml::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if own(name, command, &args) {
            continue;
        }
        let mut entries = keys("env");
        entries.extend(keys("env_vars"));
        out.push(Raw {
            name: name.clone(),
            target: McpTarget::Stdio {
                command_line: command_line(command, &args),
            },
            entries,
            enabled,
        });
    }
    Ok(out)
}

/// What a search is gathering into.
struct Gathered<'a> {
    kept: &'a BTreeSet<String>,
    found: Found,
}

impl Gathered<'_> {
    fn add(&mut self, source: McpSource, path: &Path, raws: Vec<Raw>) {
        for raw in raws {
            if self.found.servers.len() >= FOUND_MAX {
                self.found.truncated = true;
                return;
            }
            self.found.servers.push(DiscoveredMcpServer {
                kept: self.kept.contains(&raw.name),
                name: raw.name,
                target: raw.target,
                entries: raw.entries,
                source: source.clone(),
                path: path.display().to_string(),
                enabled: raw.enabled,
            });
        }
    }

    fn problem(&mut self, source: McpSource, path: &Path, problem: Trouble) {
        self.found.problems.push(McpDiscoveryProblem {
            source,
            path: path.display().to_string(),
            problem,
        });
    }

    /// Read `path`, which may be absent, and add what `parse` finds in it.
    fn file(
        &mut self,
        source: McpSource,
        path: &Path,
        follow_links: bool,
        parse: impl FnOnce(&str) -> Result<Vec<(McpSource, Raw)>, Trouble>,
    ) {
        match text_of(path, follow_links).and_then(|text| text.map(|text| parse(&text)).transpose())
        {
            Ok(Some(raws)) => {
                for (source, raw) in raws {
                    self.add(source, path, vec![raw]);
                }
            }
            Ok(None) => {}
            Err(problem) => self.problem(source, path, problem),
        }
    }
}

fn all_as(source: &McpSource, raws: Vec<Raw>) -> Vec<(McpSource, Raw)> {
    raws.into_iter().map(|raw| (source.clone(), raw)).collect()
}

fn mcp_object(text: &str, key: &str) -> Result<Value, Trouble> {
    let value = json_of(text)?;
    if !value.is_object() {
        return Err("It is not a JSON object".into());
    }
    Ok(value.get(key).cloned().unwrap_or(Value::Null))
}

/// Claude Code's file of the user: their own servers, and each project's.
fn claude_user(text: &str) -> Result<Vec<(McpSource, Raw)>, Trouble> {
    let value = json_of(text)?;
    if !value.is_object() {
        return Err("It is not a JSON object".into());
    }
    let mut out = all_as(&McpSource::ClaudeUser, json_servers(&value["mcpServers"]));
    for (project, entry) in value["projects"].as_object().into_iter().flatten() {
        let off = names_of(&entry["disabledMcpServers"]);
        for mut raw in json_servers(&entry["mcpServers"]) {
            if off.contains(&raw.name) {
                raw.enabled = Some(false);
            }
            out.push((
                McpSource::ClaudeProject {
                    project: project.clone(),
                },
                raw,
            ));
        }
    }
    Ok(out)
}

/// Look in the files of `search` and say what servers they name.
pub(crate) fn discover(search: &Search) -> Found {
    let mut gathered = Gathered {
        kept: &search.kept,
        found: Found {
            truncated: search.repositories_cut,
            ..Found::default()
        },
    };
    let mut seen = BTreeSet::new();
    let mut fresh = |path: &PathBuf| seen.insert(path.clone());
    for path in search.claude.iter().filter(|path| fresh(path)) {
        gathered.file(McpSource::ClaudeUser, path, true, claude_user);
    }
    for path in search.codex.iter().filter(|path| fresh(path)) {
        gathered.file(McpSource::Codex, path, true, |text| {
            Ok(all_as(&McpSource::Codex, codex_servers(text)?))
        });
    }
    for path in search.cursor.iter().filter(|path| fresh(path)) {
        gathered.file(McpSource::CursorUser, path, true, |text| {
            Ok(all_as(
                &McpSource::CursorUser,
                json_servers(&mcp_object(text, "mcpServers")?),
            ))
        });
    }
    for path in search.opencode.iter().filter(|path| fresh(path)) {
        gathered.file(McpSource::OpenCodeUser, path, true, |text| {
            Ok(all_as(
                &McpSource::OpenCodeUser,
                opencode_servers(&mcp_object(text, "mcp")?),
            ))
        });
    }
    for path in search.antigravity.iter().filter(|path| fresh(path)) {
        gathered.file(McpSource::Antigravity, path, true, |text| {
            Ok(all_as(
                &McpSource::Antigravity,
                json_servers(&mcp_object(text, "mcpServers")?),
            ))
        });
    }
    for repository in search.repositories.iter().take(REPOSITORIES_MAX) {
        let project = repository.display().to_string();
        let p = || project.clone();
        let claude = McpSource::ClaudeRepo { project: p() };
        gathered.file(
            claude.clone(),
            &repository.join(".mcp.json"),
            false,
            |text| {
                Ok(all_as(
                    &claude,
                    json_servers(&mcp_object(text, "mcpServers")?),
                ))
            },
        );
        let cursor = McpSource::CursorRepo { project: p() };
        gathered.file(
            cursor.clone(),
            &repository.join(".cursor").join("mcp.json"),
            false,
            |text| {
                Ok(all_as(
                    &cursor,
                    json_servers(&mcp_object(text, "mcpServers")?),
                ))
            },
        );
        let opencode = McpSource::OpenCodeRepo { project: p() };
        for name in ["opencode.json", "opencode.jsonc"] {
            gathered.file(opencode.clone(), &repository.join(name), false, |text| {
                Ok(all_as(
                    &opencode,
                    opencode_servers(&mcp_object(text, "mcp")?),
                ))
            });
        }
    }
    if search.repositories.len() > REPOSITORIES_MAX {
        gathered.found.truncated = true;
    }
    gathered.found
}

/// Where the tools of this work host's user keep their files: the usual
/// places, and those the profiles move to, and the repositories `roots`.
pub(crate) fn search_of(
    home: &Path,
    profiles: &[tsumugi_model::profile::AgentProfile],
    roots: Vec<PathBuf>,
    kept: BTreeSet<String>,
) -> Search {
    use tsumugi_model::Agent;
    let mut search = Search {
        claude: vec![home.join(".claude.json")],
        codex: vec![home.join(".codex").join("config.toml")],
        cursor: vec![home.join(".cursor").join("mcp.json")],
        opencode: ["opencode.json", "opencode.jsonc"]
            .map(|name| home.join(".config").join("opencode").join(name))
            .to_vec(),
        antigravity: vec![home.join(".gemini").join("config").join("mcp_config.json")],
        repositories_cut: roots.len() > REPOSITORIES_MAX,
        repositories: roots,
        kept,
    };
    for profile in profiles {
        let context = tsumugi_agents::AgentContext::new(profile, "");
        // The folder the agent keeps its settings in, which the skills folder
        // is a child of.
        let Some(folder) = tsumugi_agents::skills::skills_folder(&context, home)
            .and_then(|skills| skills.parent().map(Path::to_path_buf))
        else {
            continue;
        };
        match context.agent() {
            Agent::Claude => search.claude.push(if folder == home.join(".claude") {
                home.join(".claude.json")
            } else {
                folder.join(".claude.json")
            }),
            Agent::Codex => search.codex.push(folder.join("config.toml")),
            Agent::Cursor => search.cursor.push(folder.join("mcp.json")),
            Agent::OpenCode => {
                search.opencode.push(folder.join("opencode.json"));
                search.opencode.push(folder.join("opencode.jsonc"));
            }
            _ => {}
        }
    }
    search
}

/// Answer the ask: what the files of this work host's user and of the
/// repositories it knows say.
pub(crate) async fn answer(watched: &Watched) -> Result<Answer, String> {
    let roots: Vec<PathBuf> = {
        let host = watched.host();
        host.work()
            .tree()
            .tree()
            .workspaces
            .iter()
            .filter(|workspace| !workspace.scratch)
            .map(|workspace| workspace.root.clone())
            .collect()
    };
    let found = tokio::task::spawn_blocking(move || {
        let kept = match super::read(&super::root()) {
            Ok(Answer::McpServers(list)) => list
                .servers
                .iter()
                .map(|view| view.server.name.clone())
                .collect(),
            _ => BTreeSet::new(),
        };
        let profiles = crate::settings::try_load()
            .map(|settings| settings.profiles)
            .unwrap_or_default();
        discover(&search_of(
            &tsumugi_model::paths::home(),
            &profiles,
            roots,
            kept,
        ))
    })
    .await
    .map_err(|error| error.to_string())?;
    Ok(Answer::McpDiscovered {
        found: found.servers,
        problems: found.problems,
        truncated: found.truncated,
    })
}

#[cfg(test)]
mod tests;
