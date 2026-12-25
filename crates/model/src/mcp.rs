//! The MCP servers the user keeps on the work host for every new session: a
//! definition holds no secret value, only that an entry is one.

use serde::{Deserialize, Serialize};

use crate::Agent;

/// The longest name a server may have.
pub const NAME_MAX: usize = 32;
/// The most servers the work host keeps.
pub const SERVERS_MAX: usize = 100;
/// The most arguments, headers or environment entries of one server.
pub const ENTRIES_MAX: usize = 64;
/// The longest address, command, argument or value.
pub const TEXT_MAX: usize = 4096;
/// The longest secret value.
pub const SECRET_MAX: usize = 16 * 1024;

/// The name of Tsumugi's own MCP server, which no definition may take.
pub const OWN_SERVER: &str = "tsumugi";

/// A server the user keeps, for every new session of an agent that takes MCP
/// servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    /// Stable and chosen by whoever creates the entry; see [`new_id`].
    pub id: String,
    /// What the agent calls it, so its tools are `mcp__<name>__…`.
    pub name: String,
    pub enabled: bool,
    /// The agents it is given to; none is every agent that takes MCP servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<Agent>,
    /// Who is given it; see [`McpServer::scope`]. None is what a definition
    /// or a save that says nothing carries, so that such a save does not
    /// widen the scope the host holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<McpScope>,
    pub transport: McpTransport,
    #[serde(default)]
    pub origin: McpOrigin,
    /// The fingerprint the user confirmed, kept by the work host alone: what a
    /// client sends in it is ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<String>,
}

/// Which sessions are given a server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum McpScope {
    /// Every session of an agent it is for.
    #[default]
    All,
    /// Only the sessions of a bot it is turned on for.
    Bots,
}

impl From<String> for McpScope {
    /// A scope this build does not know must not read as `All`.
    fn from(value: String) -> Self {
        if value == "all" {
            Self::All
        } else {
            Self::Bots
        }
    }
}

impl McpServer {
    pub fn scope(&self) -> McpScope {
        self.scope.unwrap_or_default()
    }

    /// Whether its scope gives it to a session whose bot has the servers of
    /// the ids `granted` turned on; a session of no bot has none.
    pub fn given_to(&self, granted: &[String]) -> bool {
        self.scope() == McpScope::All || granted.contains(&self.id)
    }
}

/// How a server is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTransport {
    /// A server that listens at an address, with the headers it is asked with.
    Remote {
        url: String,
        #[serde(default)]
        headers: Vec<McpEntry>,
    },
    /// A command the agent starts and talks to on its standard input.
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<McpEntry>,
    },
}

/// A header or an environment variable of a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpEntry {
    pub name: String,
    pub value: McpValue,
}

/// Where the value of an entry comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpValue {
    /// A value kept in the definition, which every client sees.
    Plain { value: String },
    /// A value only the work host holds; a definition says no more than that.
    Secret,
    /// The value the work host's own environment has under the name, taken
    /// when a session starts. An environment entry only.
    Inherit,
}

/// Where a definition came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpOrigin {
    #[default]
    Custom,
    /// Added from the official registry. What it says of itself is the
    /// registry's, not verified.
    Registry {
        name: String,
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<String>,
    },
}

/// Whether sessions of `agent` are given the user's MCP servers: through the
/// launch (Claude, Codex, OpenCode), through the extension Tsumugi loads into
/// each Pi, or through Tsumugi's own plugin of Antigravity. Cursor takes
/// servers only from files of the user's own, and so is not given them.
pub fn taken_by(agent: Agent) -> bool {
    matches!(
        agent,
        Agent::Claude | Agent::Codex | Agent::OpenCode | Agent::Pi | Agent::Antigravity
    )
}

/// The names no definition may take: Tsumugi's own server and those of the
/// connectors of a bot.
pub fn reserved_names() -> Vec<String> {
    std::iter::once(OWN_SERVER.to_owned())
        .chain(crate::connector::CATALOG.iter().flat_map(|connector| {
            connector
                .servers
                .iter()
                .map(|server| server.name.to_owned())
        }))
        .collect()
}

/// The command line a stdio server is run with, as a person would type it.
pub fn command_line(command: &str, args: &[String]) -> String {
    shell_words::join(std::iter::once(command).chain(args.iter().map(String::as_str)))
}

/// The command and arguments of a command line as a person typed it; none
/// when it is empty or its quotes do not close.
pub fn split_command_line(line: &str) -> Option<(String, Vec<String>)> {
    let mut words = shell_words::split(line).ok()?.into_iter();
    let command = words.next()?;
    Some((command, words.collect()))
}

/// A new stable id for an entry.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Why `name` cannot be a server's name.
pub fn name_problem(name: &str) -> Option<String> {
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Some(format!("A name has 1 to {NAME_MAX} characters"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Some("A name holds only a-z, 0-9, _ and -".into());
    }
    if reserved_names().iter().any(|reserved| reserved == name) {
        return Some(format!("{name} is a name Tsumugi uses itself"));
    }
    None
}

/// Why `url` cannot be the address of a remote server: https, or http to this
/// machine only, and no credentials in it.
pub fn url_problem(url: &str) -> Option<String> {
    if url.is_empty() || url.chars().count() > TEXT_MAX {
        return Some("An address has 1 to 4096 characters".into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Some("An address has no spaces or control characters".into());
    }
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Some("An address starts with https://".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Some("An address holds no credentials; put them in a header".into());
    }
    let host = match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    if host.is_empty() {
        return Some("An address names a host".into());
    }
    if !secure && !matches!(host, "localhost" | "127.0.0.1" | "::1") {
        return Some("http is for localhost only; use https".into());
    }
    None
}

fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 128
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn header_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}

/// What is wrong with the shape of `server`, beyond its name being taken by
/// another: empty when it can be saved.
pub fn problems(server: &McpServer) -> Vec<String> {
    let mut found = Vec::new();
    found.extend(name_problem(&server.name));
    if server.id.is_empty()
        || server.id.len() > 64
        || !server
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        found.push("An id has 1 to 64 letters, digits, - or _".into());
    }
    match &server.transport {
        McpTransport::Remote { url, headers } => {
            found.extend(url_problem(url));
            entries(headers, true, &mut found);
        }
        McpTransport::Stdio { command, args, env } => {
            if command.trim().is_empty() {
                found.push("A command is needed".into());
            }
            if command.chars().count() > TEXT_MAX || command.chars().any(char::is_control) {
                found.push("A command has no control characters and at most 4096".into());
            }
            if args.len() > ENTRIES_MAX {
                found.push(format!("At most {ENTRIES_MAX} arguments"));
            }
            if args
                .iter()
                .any(|arg| arg.contains('\0') || arg.chars().count() > TEXT_MAX)
            {
                found.push("An argument has no NUL and at most 4096 characters".into());
            }
            entries(env, false, &mut found);
        }
    }
    found
}

fn entries(list: &[McpEntry], header: bool, found: &mut Vec<String>) {
    let what = if header {
        "header"
    } else {
        "environment variable"
    };
    if list.len() > ENTRIES_MAX {
        found.push(format!("At most {ENTRIES_MAX} {what}s"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for entry in list {
        let ok = if header {
            header_name_ok(&entry.name)
        } else {
            env_name_ok(&entry.name)
        };
        if !ok {
            found.push(format!("{:?} is not a {what} name", entry.name));
        }
        let key = if header {
            entry.name.to_ascii_lowercase()
        } else {
            entry.name.clone()
        };
        if !seen.insert(key) {
            found.push(format!("The {what} {} is given twice", entry.name));
        }
        match &entry.value {
            McpValue::Plain { value } => {
                let bad = value.contains('\0')
                    || value.chars().count() > TEXT_MAX
                    || (header && value.contains(['\r', '\n']));
                if bad {
                    found.push(format!("The value of {} cannot be sent", entry.name));
                }
            }
            McpValue::Inherit if header => {
                found.push(format!(
                    "The header {} cannot take its value from the environment",
                    entry.name
                ));
            }
            McpValue::Secret | McpValue::Inherit => {}
        }
    }
}

impl McpTransport {
    /// The entries, headers or environment, of the transport.
    pub fn entries(&self) -> &[McpEntry] {
        match self {
            Self::Remote { headers, .. } => headers,
            Self::Stdio { env, .. } => env,
        }
    }

    /// The names of the entries that are secrets.
    pub fn secret_names(&self) -> impl Iterator<Item = &str> {
        self.entries()
            .iter()
            .filter(|entry| entry.value == McpValue::Secret)
            .map(|entry| entry.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str) -> McpServer {
        McpServer {
            id: "a1".into(),
            name: name.into(),
            enabled: false,
            agents: vec![],
            scope: None,
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "pkg@1".into()],
                env: vec![],
            },
            origin: McpOrigin::Custom,
            reviewed: None,
        }
    }

    #[test]
    fn a_name_is_lowercase_letters_digits_underscore_and_hyphen_up_to_32() {
        for ok in ["a", "my-server_2", &"x".repeat(32)] {
            assert_eq!(name_problem(ok), None, "{ok}");
        }
        for bad in ["", "Upper", "a b", "a.b", "日本語", &"x".repeat(33)] {
            assert!(name_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_own_server_and_every_connector_server_are_reserved() {
        assert!(name_problem("tsumugi").is_some());
        for connector in crate::connector::CATALOG {
            for server in connector.servers {
                assert!(name_problem(server.name).is_some(), "{}", server.name);
            }
        }
        assert!(reserved_names().contains(&"slack".to_owned()));
    }

    #[test]
    fn only_https_or_http_to_this_machine_is_an_address() {
        for ok in [
            "https://mcp.example.com/mcp",
            "https://example.com:8443/x?y=1",
            "http://localhost:8080/mcp",
            "http://127.0.0.1/mcp",
            "http://[::1]:9/mcp",
        ] {
            assert_eq!(url_problem(ok), None, "{ok}");
        }
        for bad in [
            "",
            "ftp://example.com",
            "example.com",
            "http://example.com/mcp",
            "http://localhost.evil.com/",
            "https://",
            "https://user:pw@example.com/",
            "https://example.com/a b",
            "http://localhost@evil.com/",
        ] {
            assert!(url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn a_definition_of_a_command_with_good_entries_has_no_problems() {
        let mut server = stdio("files");
        server.transport = McpTransport::Stdio {
            command: "uvx".into(),
            args: vec![],
            env: vec![
                McpEntry {
                    name: "TOKEN".into(),
                    value: McpValue::Secret,
                },
                McpEntry {
                    name: "HOME".into(),
                    value: McpValue::Inherit,
                },
                McpEntry {
                    name: "MODE".into(),
                    value: McpValue::Plain { value: "x".into() },
                },
            ],
        };
        assert_eq!(problems(&server), Vec::<String>::new());
    }

    #[test]
    fn entries_have_valid_unique_names_and_a_header_cannot_inherit() {
        let entry = |name: &str, value| McpEntry {
            name: name.into(),
            value,
        };
        let mut server = stdio("files");
        server.transport = McpTransport::Stdio {
            command: "x".into(),
            args: vec![],
            env: vec![
                entry("1BAD", McpValue::Secret),
                entry("A", McpValue::Secret),
                entry("A", McpValue::Inherit),
            ],
        };
        assert_eq!(problems(&server).len(), 2);
        let mut remote = stdio("r");
        remote.transport = McpTransport::Remote {
            url: "https://example.com/mcp".into(),
            headers: vec![
                entry("Authorization", McpValue::Secret),
                entry("authorization", McpValue::Secret),
                entry("X-Env", McpValue::Inherit),
                entry(
                    "X-Plain",
                    McpValue::Plain {
                        value: "a\r\nb: c".into(),
                    },
                ),
                entry("bad name", McpValue::Secret),
            ],
        };
        assert_eq!(problems(&remote).len(), 4);
    }

    #[test]
    fn a_command_is_needed_and_an_id_is_plain() {
        let mut server = stdio("files");
        server.transport = McpTransport::Stdio {
            command: "  ".into(),
            args: vec![],
            env: vec![],
        };
        server.id = "has space".into();
        assert_eq!(problems(&server).len(), 2);
    }

    #[test]
    fn a_command_line_splits_into_a_command_and_its_arguments() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(
            split_command_line(r#"npx -y "my pkg@1""#),
            Some(("npx".into(), args(&["-y", "my pkg@1"])))
        );
        assert_eq!(split_command_line("uvx"), Some(("uvx".into(), vec![])));
        assert_eq!(split_command_line("  "), None);
        assert_eq!(split_command_line(r#"npx "open"#), None);
        let (command, rest) = split_command_line("a 'b c' d").unwrap();
        assert_eq!(command_line(&command, &rest), "a 'b c' d");
    }

    #[test]
    fn a_new_id_is_accepted_and_unique() {
        let (a, b) = (new_id(), new_id());
        assert_ne!(a, b);
        let mut server = stdio("files");
        server.id = a;
        assert!(problems(&server).is_empty());
    }

    #[test]
    fn a_definition_round_trips_and_says_a_secret_is_one_without_a_value() {
        let mut server = stdio("files");
        server.agents = vec![Agent::Claude];
        server.transport = McpTransport::Remote {
            url: "https://example.com/mcp".into(),
            headers: vec![McpEntry {
                name: "Authorization".into(),
                value: McpValue::Secret,
            }],
        };
        server.origin = McpOrigin::Registry {
            name: "io.github.a/b".into(),
            version: "1.0.0".into(),
            repository: Some("https://github.com/a/b".into()),
        };
        let json = serde_json::to_string(&server).unwrap();
        assert_eq!(serde_json::from_str::<McpServer>(&json).unwrap(), server);
        assert!(json.contains(r#""value":{"kind":"secret"}"#), "{json}");
        let plain: McpServer = serde_json::from_str(
            r#"{"id":"a","name":"n","enabled":true,"transport":{"kind":"stdio","command":"x"}}"#,
        )
        .unwrap();
        assert_eq!(plain.origin, McpOrigin::Custom);
        assert!(plain.agents.is_empty());
    }

    #[test]
    fn a_scope_is_all_unless_said_and_an_unknown_one_is_never_all() {
        let read = |extra: &str| -> McpServer {
            serde_json::from_str(&format!(
                r#"{{"id":"a","name":"n","enabled":true,"transport":{{"kind":"stdio","command":"x"}}{extra}}}"#
            ))
            .unwrap()
        };
        assert_eq!(read("").scope, None);
        assert_eq!(read("").scope(), McpScope::All);
        assert_eq!(read(r#","scope":"all""#).scope(), McpScope::All);
        assert_eq!(read(r#","scope":"bots""#).scope(), McpScope::Bots);
        assert_eq!(read(r#","scope":"projects""#).scope(), McpScope::Bots);
        assert!(!serde_json::to_string(&read("")).unwrap().contains("scope"));
        assert!(
            serde_json::to_string(&read(r#","scope":"bots""#))
                .unwrap()
                .contains(r#""scope":"bots""#)
        );
    }

    #[test]
    fn a_server_for_selected_bots_is_given_only_to_a_bot_it_is_on_for() {
        let mut server = stdio("files");
        assert!(server.given_to(&[]));
        server.scope = Some(McpScope::Bots);
        assert!(!server.given_to(&[]));
        assert!(!server.given_to(&["other".into()]));
        assert!(server.given_to(&["other".into(), "a1".into()]));
    }

    #[test]
    fn the_agents_with_a_way_that_leaves_their_own_files_alone_take_the_servers() {
        for agent in Agent::ALL {
            let wants = matches!(
                agent,
                Agent::Claude | Agent::Codex | Agent::OpenCode | Agent::Pi | Agent::Antigravity
            );
            assert_eq!(taken_by(agent), wants, "{agent:?}");
        }
    }
}
