//! The MCP servers the user keeps once on the work host for every new session
//! of an agent that takes them. The definitions are a file of the data folder;
//! the values of their secrets are another, private one. A secret value is
//! written once and never leaves this process: not in an answer, an event, a
//! log line, a debug print or an error. [`enabled_for`] is what a launch asks
//! for, and the only place values are resolved.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tsumugi_model::Agent;
use tsumugi_model::mcp::{
    self, McpEntry, McpOrigin, McpScope, McpServer, McpTransport, McpValue, SECRET_MAX, SERVERS_MAX,
};
use tsumugi_protocol::{
    Answer, Ask, McpEntryKind, McpProblem, McpProvider, McpRefusal, McpRefused, McpReview,
    McpReviewEntry, McpReviewed, McpServerEdit, McpServerList, McpServerView, McpTarget,
};

pub(crate) mod discovery;
pub(crate) mod launch;
pub(crate) mod probe;
pub(crate) mod registry;
pub(crate) mod run;

#[cfg(test)]
pub(crate) mod fixture;

/// The folder the work host keeps its MCP servers in.
pub(crate) fn root() -> PathBuf {
    crate::paths::data_dir().join("mcp")
}

fn servers_file(dir: &Path) -> PathBuf {
    dir.join("servers.json")
}

fn secrets_file(dir: &Path) -> PathBuf {
    dir.join("secrets.json")
}

/// What the two files hold. It has no `Debug` of its own: the values are in it.
#[derive(Default)]
struct Held {
    servers: Vec<McpServer>,
    /// The values by server id, then by the name of the entry.
    secrets: BTreeMap<String, BTreeMap<String, String>>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("servers", &self.servers.len())
            .field("secrets", &"<secret>")
            .finish()
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct ServersFile {
    #[serde(default)]
    servers: Vec<McpServer>,
}

fn load(dir: &Path) -> Result<Held, String> {
    let servers = match std::fs::read(servers_file(dir)) {
        Ok(bytes) => {
            serde_json::from_slice::<ServersFile>(&bytes)
                .map_err(|_| format!("{} cannot be read", servers_file(dir).display()))?
                .servers
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.to_string()),
    };
    let secrets = match std::fs::read(secrets_file(dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| format!("{} cannot be read", secrets_file(dir).display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error.to_string()),
    };
    Ok(Held { servers, secrets })
}

fn write(dir: &Path, held: &Held) -> Result<(), String> {
    let secrets = serde_json::to_vec_pretty(&held.secrets).map_err(|e| e.to_string())?;
    let servers = serde_json::to_vec_pretty(&ServersFile {
        servers: held.servers.clone(),
    })
    .map_err(|e| e.to_string())?;
    // The values first: a definition never names a secret that has none kept
    // for it by a crash between the two.
    tsumugi_sys::fs::replace(secrets_file(dir), secrets, 0o600).map_err(|e| e.to_string())?;
    tsumugi_sys::fs::replace(servers_file(dir), servers, 0o600).map_err(|e| e.to_string())
}

/// The one lock of the folder, held until the returned file is dropped.
/// A change takes it exclusively; a launch reading the two files takes it
/// shared so that it never sees one of a save and not the other.
pub(crate) fn locked(dir: &Path, exclusive: bool) -> Result<std::fs::File, String> {
    use tsumugi_sys::fs::OpenOptionsExt;
    tsumugi_sys::fs::private_dir(dir).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(dir.join("mcp.lock"))
        .map_err(|e| e.to_string())?;
    if exclusive {
        lock.lock()
    } else {
        lock.lock_shared()
    }
    .map_err(|e| e.to_string())?;
    Ok(lock)
}

pub(crate) fn definition(dir: &Path, id: &str) -> Result<McpServer, String> {
    load(dir)?
        .servers
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Server no longer exists".into())
}

fn secret_set(held: &Held, server: &McpServer) -> Vec<String> {
    let kept = held.secrets.get(&server.id);
    server
        .transport
        .secret_names()
        .filter(|name| kept.is_some_and(|values| values.contains_key(*name)))
        .map(str::to_owned)
        .collect()
}

/// Changes whenever a definition changes or a secret is set or cleared, and
/// holds no secret value.
fn revision(held: &Held) -> String {
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&held.servers).unwrap_or_default());
    for server in &held.servers {
        for name in secret_set(held, server) {
            hash.update(format!("\0{}/{name}", server.id));
        }
    }
    hex(&hash.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a confirmation names: what runs, apart from the name it is called by
/// and whether it is enabled.
pub(crate) fn fingerprint(server: &McpServer) -> String {
    let canonical = serde_json::to_vec(&(&server.transport, &server.origin)).unwrap_or_default();
    hex(&Sha256::digest(canonical))
}

fn list(held: &Held) -> McpServerList {
    McpServerList {
        revision: revision(held),
        servers: held
            .servers
            .iter()
            .map(|server| McpServerView {
                server: server.clone(),
                fingerprint: fingerprint(server),
                secrets_set: secret_set(held, server),
            })
            .collect(),
        reserved: mcp::reserved_names(),
        agents: Agent::ALL
            .into_iter()
            .filter(|a| mcp::taken_by(*a))
            .collect(),
    }
}

fn target(transport: &McpTransport) -> McpTarget {
    match transport {
        McpTransport::Remote { url, .. } => McpTarget::Remote { url: url.clone() },
        McpTransport::Stdio { command, args, .. } => McpTarget::Stdio {
            command_line: mcp::command_line(command, args),
        },
    }
}

/// What the user is shown before something they added is let run.
fn review(
    server: &McpServer,
    before: Option<&McpServer>,
    held: &Held,
    given: &BTreeSet<&str>,
) -> McpReview {
    let kept = held.secrets.get(&server.id);
    let changed =
        before.is_some_and(|before| target(&before.transport) != target(&server.transport));
    let secrets_kept = if changed {
        server
            .transport
            .secret_names()
            .filter(|name| !given.contains(name) && kept.is_some_and(|v| v.contains_key(*name)))
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    McpReview {
        id: server.id.clone(),
        name: server.name.clone(),
        fingerprint: fingerprint(server),
        provider: match &server.origin {
            McpOrigin::Custom => McpProvider::Custom,
            McpOrigin::Registry {
                name,
                version,
                repository,
            } => McpProvider::Registry {
                name: name.clone(),
                publisher: name.split('/').next().unwrap_or_default().to_owned(),
                version: version.clone(),
                repository: repository.clone(),
            },
        },
        target: target(&server.transport),
        entries: server
            .transport
            .entries()
            .iter()
            .map(review_entry)
            .collect(),
        secrets_kept,
        is_new: before.is_none(),
    }
}

fn review_entry(entry: &McpEntry) -> McpReviewEntry {
    let (how, value) = match &entry.value {
        McpValue::Plain { value } => (McpEntryKind::Plain, Some(value.clone())),
        McpValue::Secret => (McpEntryKind::Secret, None),
        McpValue::Inherit => (McpEntryKind::Inherit, None),
    };
    McpReviewEntry {
        name: entry.name.clone(),
        how,
        value,
    }
}

fn refused(reason: McpRefusal, held: &Held) -> Answer {
    Answer::McpServersRefused(Box::new(McpRefused {
        reason,
        current: list(held),
    }))
}

fn problem(id: &str, message: impl Into<String>) -> McpProblem {
    McpProblem {
        id: id.to_owned(),
        message: message.into(),
    }
}

/// Answer the read: the list as it is kept.
pub(crate) fn read(dir: &Path) -> Result<Answer, String> {
    let _lock = locked(dir, false)?;
    Ok(Answer::McpServers(Box::new(list(&load(dir)?))))
}

/// Replace the list with `edits` if `expected` is still its revision, writing
/// the secret values given. Nothing is written when the answer is a refusal.
fn save_in(
    store: &mut crate::delegation::store::Store,
    dir: &Path,
    expected: &str,
    edits: Vec<McpServerEdit>,
    reviewed: &[McpReviewed],
) -> Result<Answer, String> {
    let _lock = locked(dir, true)?;
    let held = load(dir)?;
    if revision(&held) != expected {
        return Ok(refused(McpRefusal::Stale, &held));
    }
    let mut problems = Vec::new();
    if edits.len() > SERVERS_MAX {
        problems.push(problem("", format!("At most {SERVERS_MAX} servers")));
    }
    let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
    let mut next = Held::default();
    let mut needs = Vec::new();
    let mut clear = Vec::new();
    for edit in edits {
        let mut server = edit.server;
        let before = held.servers.iter().find(|kept| kept.id == server.id);
        for message in mcp::problems(&server) {
            problems.push(problem(&server.id, message));
        }
        if !ids.insert(server.id.clone()) {
            problems.push(problem(&server.id, "The id is used twice"));
        }
        if !names.insert(server.name.clone()) {
            problems.push(problem(
                &server.id,
                format!("The name {} is used twice", server.name),
            ));
        }
        // What is kept stays for the entries still secrets, and what is given
        // replaces it. A value is never put in a message.
        let mut values: BTreeMap<String, String> = held
            .secrets
            .get(&server.id)
            .into_iter()
            .flatten()
            .filter(|(name, _)| server.transport.secret_names().any(|n| n == name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let mut given = BTreeSet::new();
        for input in &edit.secrets {
            let value = input.value.expose();
            let header = matches!(server.transport, McpTransport::Remote { .. });
            if !server.transport.secret_names().any(|n| n == input.name) {
                problems.push(problem(
                    &server.id,
                    format!("{} is not a secret entry of the server", input.name),
                ));
            } else if value.is_empty()
                || value.chars().count() > SECRET_MAX
                || value.contains('\0')
                || (header && value.contains(['\r', '\n']))
            {
                problems.push(problem(
                    &server.id,
                    format!("The value of {} cannot be kept", input.name),
                ));
            } else {
                values.insert(input.name.clone(), value.to_owned());
                given.insert(input.name.as_str());
            }
        }
        if server.enabled {
            for name in server.transport.secret_names() {
                if !values.contains_key(name) {
                    problems.push(problem(
                        &server.id,
                        format!("The secret {name} has no value"),
                    ));
                }
            }
        }
        server.scope = server.scope.or_else(|| before.and_then(|kept| kept.scope));
        // Clients can reuse a removed id. Clear old selections on entry
        // to Bots too, in case an earlier cleanup was interrupted.
        if before.map(McpServer::scope) != Some(server.scope()) {
            clear.push(server.id.clone());
        }
        // Only the work host says what was confirmed.
        server.reviewed = before.and_then(|kept| kept.reviewed.clone());
        let fingerprint = fingerprint(&server);
        if reviewed
            .iter()
            .any(|r| r.id == server.id && r.fingerprint == fingerprint)
        {
            server.reviewed = Some(fingerprint.clone());
        }
        if server.enabled && server.reviewed.as_deref() != Some(fingerprint.as_str()) {
            needs.push(review(&server, before, &held, &given));
        }
        if !values.is_empty() {
            next.secrets.insert(server.id.clone(), values);
        }
        next.servers.push(server);
    }
    if !problems.is_empty() {
        return Ok(refused(McpRefusal::Invalid { problems }, &held));
    }
    if !needs.is_empty() {
        return Ok(refused(McpRefusal::NeedsReview { reviews: needs }, &held));
    }
    for old in &held.servers {
        if !ids.contains(&old.id) {
            clear.push(old.id.clone());
        }
        if let McpTransport::Remote { url, .. } = &old.transport
            && !next.servers.iter().any(|s| {
                s.id == old.id
                    && matches!(
                        &s.transport,
                        McpTransport::Remote { url: new, headers }
                            if url == new && !headers.iter().any(|entry| entry.name.eq_ignore_ascii_case("authorization"))
                    )
            })
        {
            crate::connectors::remote::forget(dir, &old.id)?;
        }
    }
    let ids: Vec<_> = clear.iter().map(String::as_str).collect();
    let mut replaced = false;
    if let Err(error) = store.clear_mcp_grants(&ids, || {
        write(dir, &next)?;
        replaced = true;
        Ok(())
    }) {
        if replaced {
            write(dir, &held).map_err(|restore| {
                format!("{error}. Could not restore MCP definitions: {restore}")
            })?;
        }
        return Err(error);
    }
    Ok(Answer::McpServersSaved(Box::new(list(&next))))
}

/// A server a session is launched with, its secrets resolved. Only the host's
/// launch has one, and it prints no value.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ResolvedServer {
    pub id: String,
    pub name: String,
    pub transport: ResolvedTransport,
    /// The environment variables whose values are taken from the environment
    /// the server is started in.
    pub inherited: Vec<String>,
    /// Whether only the sessions of a bot it is turned on for are given it.
    pub bots_only: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ResolvedTransport {
    Remote {
        url: String,
        headers: Vec<(String, String)>,
    },
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
}

fn names(pairs: &[(String, String)]) -> Vec<&str> {
    pairs.iter().map(|(name, _)| name.as_str()).collect()
}

impl ResolvedTransport {
    /// The values a text of this server's must not show: every header and
    /// environment value, however it was given.
    pub(crate) fn values(&self) -> Vec<&str> {
        let pairs = match self {
            Self::Remote { headers, .. } => headers,
            Self::Stdio { env, .. } => env,
        };
        pairs.iter().map(|(_, value)| value.as_str()).collect()
    }
}

impl std::fmt::Debug for ResolvedTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote { url, headers } => f
                .debug_struct("Remote")
                .field("url", url)
                .field("headers", &names(headers))
                .field("values", &"<redacted>")
                .finish(),
            Self::Stdio { command, args, env } => f
                .debug_struct("Stdio")
                .field("command", command)
                .field("args", &args.len())
                .field("env", &names(env))
                .field("values", &"<redacted>")
                .finish(),
        }
    }
}

impl std::fmt::Debug for ResolvedServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedServer")
            .field("name", &self.name)
            .field("transport", &self.transport)
            .field("inherited", &self.inherited)
            .finish()
    }
}

/// Why a kept server cannot be started. No text of it holds a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unrunnable {
    NotFound,
    Disabled,
    /// What it is now is not what the user confirmed.
    NotReviewed,
    Invalid(String),
    /// The secrets of the definition that have no value.
    MissingSecret(Vec<String>),
}

impl std::fmt::Display for Unrunnable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("no such server is kept"),
            Self::Disabled => f.write_str("the server is disabled"),
            Self::NotReviewed => {
                f.write_str("the server is not confirmed as it is: review it in Tsumugi")
            }
            Self::Invalid(why) => write!(f, "the definition is not valid: {why}"),
            Self::MissingSecret(names) => {
                write!(f, "no value is kept for the secret {}", names.join(", "))
            }
        }
    }
}

/// How a kept server is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key<'a> {
    Name(&'a str),
    Id(&'a str),
}

/// `server` as a launch is given it, if it can be started: enabled, confirmed
/// at the fingerprint it has now, valid and with every secret held.
fn resolve(
    held: &Held,
    server: &McpServer,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<ResolvedServer, Unrunnable> {
    if !server.enabled {
        return Err(Unrunnable::Disabled);
    }
    if server.reviewed.as_deref() != Some(fingerprint(server).as_str()) {
        return Err(Unrunnable::NotReviewed);
    }
    // A file written by hand is checked as a save is.
    let problems = mcp::problems(server);
    if !problems.is_empty() {
        return Err(Unrunnable::Invalid(problems.join("; ")));
    }
    let kept = held.secrets.get(&server.id);
    let mut missing = Vec::new();
    let mut resolve = |entries: &[McpEntry]| -> Vec<(String, String)> {
        entries
            .iter()
            .filter_map(|entry| {
                let value = match &entry.value {
                    McpValue::Plain { value } => Some(value.clone()),
                    McpValue::Secret => kept.and_then(|v| v.get(&entry.name)).cloned(),
                    McpValue::Inherit => environment(&entry.name),
                };
                if value.is_none() && entry.value == McpValue::Secret {
                    missing.push(entry.name.clone());
                }
                value.map(|value| (entry.name.clone(), value))
            })
            .collect()
    };
    let transport = match &server.transport {
        McpTransport::Remote { url, headers } => ResolvedTransport::Remote {
            url: url.clone(),
            headers: resolve(headers),
        },
        McpTransport::Stdio { command, args, env } => ResolvedTransport::Stdio {
            command: command.clone(),
            args: args.clone(),
            env: resolve(env),
        },
    };
    if !missing.is_empty() {
        return Err(Unrunnable::MissingSecret(missing));
    }
    Ok(ResolvedServer {
        id: server.id.clone(),
        name: server.name.clone(),
        bots_only: server.scope() == McpScope::Bots,
        transport,
        inherited: server
            .transport
            .entries()
            .iter()
            .filter(|entry| entry.value == McpValue::Inherit)
            .map(|entry| entry.name.clone())
            .collect(),
    })
}

/// The servers a new session of `agent` is launched with: enabled, confirmed
/// at the fingerprint they have now, and given to the agent. `granted` holds
/// the ids of those for selected bots that the session's bot has on; a session
/// of no bot has none. Secrets come from the private file and inherited
/// variables from this process's environment.
pub(crate) fn enabled_for(agent: Agent, granted: &[String]) -> Vec<ResolvedServer> {
    enabled_in(
        &root(),
        agent,
        &|name| std::env::var(name).ok(),
        &|server| server.given_to(granted),
    )
}

/// Every server `agent` could be given, those for selected bots included, for
/// a declaration shared by all its sessions: the wrapper decides which of them
/// start.
pub(crate) fn declared_for(agent: Agent) -> Vec<ResolvedServer> {
    enabled_in(&root(), agent, &|name| std::env::var(name).ok(), &|_| true)
}

/// Hold the scope stable until the grant has been recorded.
pub(crate) fn grantable(dir: &Path, id: &str) -> Result<std::fs::File, String> {
    let lock = locked(dir, false)?;
    match definition(dir, id)?.scope() {
        McpScope::Bots => Ok(lock),
        McpScope::All => Err("The server is for all sessions already".into()),
    }
}

/// The servers of `dir` for selected bots, as a client would be shown them.
pub(crate) fn for_selected_bots(dir: &Path) -> Result<Vec<McpServerView>, String> {
    let _lock = locked(dir, false)?;
    Ok(list(&load(dir)?)
        .servers
        .into_iter()
        .filter(|view| view.server.scope() == McpScope::Bots)
        .collect())
}

pub(crate) fn enabled_in(
    dir: &Path,
    agent: Agent,
    environment: &dyn Fn(&str) -> Option<String>,
    given: &dyn Fn(&McpServer) -> bool,
) -> Vec<ResolvedServer> {
    if !mcp::taken_by(agent) || !servers_file(dir).exists() {
        return Vec::new();
    }
    let held = match locked(dir, false).and_then(|_lock| load(dir)) {
        Ok(held) => held,
        Err(error) => {
            tracing::warn!(%error, "the MCP servers cannot be read; sessions start without them");
            return Vec::new();
        }
    };
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    for server in &held.servers {
        let for_agent = server.agents.is_empty() || server.agents.contains(&agent);
        if !(server.enabled && for_agent && given(server)) {
            continue;
        }
        match resolve(&held, server, environment) {
            Ok(resolved) if taken.insert(server.name.as_str()) => out.push(resolved),
            Ok(_) => {
                tracing::warn!(name = %server.name, "an MCP server name is used twice; it is left out");
            }
            Err(Unrunnable::MissingSecret(missing)) => {
                tracing::warn!(name = %server.name, ?missing, "an MCP server lacks a secret; it is left out");
            }
            // Not confirmed as it is, or not valid: nothing to say of what the
            // user did not confirm beyond that it is left out.
            Err(why) => {
                tracing::warn!(name = %server.name, %why, "an MCP server is not valid; it is left out");
            }
        }
    }
    out
}

/// The kept server `key` names of the folder `dir`, as a launch would be
/// given it, or why it cannot be started.
pub(crate) fn resolved_in(
    dir: &Path,
    key: Key,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<ResolvedServer, Unrunnable> {
    if !servers_file(dir).exists() {
        return Err(Unrunnable::NotFound);
    }
    let held = locked(dir, false)
        .and_then(|_lock| load(dir))
        .map_err(|_| Unrunnable::Invalid("the definitions cannot be read".into()))?;
    let server = held
        .servers
        .iter()
        .find(|server| match key {
            Key::Name(name) => server.name == name,
            Key::Id(id) => server.id == id,
        })
        .ok_or(Unrunnable::NotFound)?;
    resolve(&held, server, environment)
}

/// Answer one of the asks for the user's MCP servers.
pub(crate) async fn answer(ask: Ask) -> Result<Answer, String> {
    let blocking = |work: Box<dyn FnOnce() -> Result<Answer, String> + Send>| async move {
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|error| error.to_string())?
    };
    match ask {
        Ask::McpOAuth { id, action } => {
            blocking(Box::new(move || {
                crate::connectors::remote::answer(&root(), &id, *action)
            }))
            .await
        }
        Ask::ReadMcpServers => blocking(Box::new(|| read(&root()))).await,
        Ask::SaveMcpServers {
            expected_revision,
            servers,
            reviewed,
        } => {
            use crate::delegation::app;
            app::with_store(&app::root(), move |store| {
                Ok(save_in(
                    store,
                    &root(),
                    &expected_revision,
                    servers,
                    &reviewed,
                ))
            })
            .await
            .map_err(|error| error.to_string())?
        }
        Ask::SearchMcpRegistry {
            query,
            cursor,
            limit,
        } => {
            blocking(Box::new(move || {
                Ok(registry::answer(
                    &registry::curl,
                    &query,
                    cursor.as_deref(),
                    limit,
                ))
            }))
            .await
        }
        Ask::ProbeMcpServer { id } => {
            blocking(Box::new(move || {
                let status = probe::probe(&id);
                Ok(Answer::McpProbed { id, status })
            }))
            .await
        }
        _ => Err("Not an ask for MCP servers".into()),
    }
}

#[cfg(test)]
mod tests;
