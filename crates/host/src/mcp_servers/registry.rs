//! Searching the official MCP registry from the work host. What it lists
//! becomes candidates with a draft definition to review; nothing is added.
//! The request goes through an injected fetch so that tests never reach the
//! network.

use std::io::Read;
use std::process::{Command, Stdio};

use serde::Deserialize;
use tsumugi_model::mcp::{self, McpEntry, McpOrigin, McpTransport, McpValue};
use tsumugi_protocol::{
    Answer, MCP_SEARCH_MIN, McpCandidate, McpDraft, McpField, McpOption, McpOptionSource,
    McpRegistryError, McpRegistryPage,
};

const SERVERS: &str = "https://registry.modelcontextprotocol.io/v0.1/servers";
/// The most bytes of a reply that are read.
pub(crate) const MAX_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT_SECONDS: &str = "15";
const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 50;
const QUERY_MAX: usize = 200;

/// What the registry answered, whatever its status.
pub(crate) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Why no reply came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchError {
    Timeout,
    Offline,
    TooLarge,
}

/// Fetch an address with a GET.
pub(crate) type Fetch<'a> = &'a dyn Fn(&str) -> Result<Reply, FetchError>;

/// Answer a search: the page, or the typed reason there is none.
pub(crate) fn answer(
    fetch: Fetch,
    query: &str,
    cursor: Option<&str>,
    limit: Option<u32>,
) -> Answer {
    match search(fetch, query, cursor, limit) {
        Ok(page) => Answer::McpRegistry(Box::new(page)),
        Err(error) => Answer::McpRegistryFailed { error },
    }
}

pub(crate) fn search(
    fetch: Fetch,
    query: &str,
    cursor: Option<&str>,
    limit: Option<u32>,
) -> Result<McpRegistryPage, McpRegistryError> {
    let query = query.trim();
    if query.chars().count() < MCP_SEARCH_MIN as usize {
        return Err(McpRegistryError::QueryTooShort {
            min: MCP_SEARCH_MIN,
        });
    }
    let query: String = query.chars().take(QUERY_MAX).collect();
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let mut url = format!(
        "{SERVERS}?version=latest&limit={limit}&search={}",
        escape(&query)
    );
    if let Some(cursor) = cursor.filter(|cursor| !cursor.is_empty()) {
        url.push_str("&cursor=");
        url.push_str(&escape(cursor));
    }
    let reply = fetch(&url).map_err(|error| match error {
        FetchError::Timeout => McpRegistryError::Timeout,
        FetchError::Offline => McpRegistryError::Offline,
        FetchError::TooLarge => McpRegistryError::TooLarge,
    })?;
    if reply.body.len() > MAX_BYTES {
        return Err(McpRegistryError::TooLarge);
    }
    if reply.status != 200 {
        return Err(McpRegistryError::Status { code: reply.status });
    }
    page(&reply.body).ok_or(McpRegistryError::BadResponse)
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[derive(Deserialize)]
struct Listing {
    servers: Vec<Item>,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Deserialize, Default)]
struct Metadata {
    #[serde(default, rename = "nextCursor")]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    server: Server,
}

#[derive(Deserialize)]
struct Server {
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    repository: Option<Repository>,
    #[serde(default, rename = "websiteUrl")]
    website_url: Option<String>,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    remotes: Vec<Remote>,
}

#[derive(Deserialize)]
struct Repository {
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct Remote {
    #[serde(rename = "type")]
    transport: String,
    url: String,
    #[serde(default)]
    headers: Vec<Input>,
}

#[derive(Deserialize)]
struct Package {
    #[serde(rename = "registryType")]
    registry_type: String,
    identifier: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    transport: Option<PackageTransport>,
    #[serde(default, rename = "runtimeArguments")]
    runtime_arguments: Vec<Argument>,
    #[serde(default, rename = "packageArguments")]
    package_arguments: Vec<Argument>,
    #[serde(default, rename = "environmentVariables")]
    environment_variables: Vec<Input>,
}

#[derive(Deserialize)]
struct PackageTransport {
    #[serde(rename = "type")]
    kind: String,
}

/// A header or an environment variable.
#[derive(Deserialize)]
struct Input {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "isRequired")]
    required: bool,
    #[serde(default, rename = "isSecret")]
    secret: bool,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    default: Option<String>,
}

#[derive(Deserialize)]
struct Argument {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default, rename = "isRequired")]
    required: bool,
}

fn page(body: &[u8]) -> Option<McpRegistryPage> {
    let listing: Listing = serde_json::from_slice(body).ok()?;
    Some(McpRegistryPage {
        candidates: listing
            .servers
            .into_iter()
            .filter(|item| !item.server.name.is_empty())
            .map(|item| candidate(item.server))
            .collect(),
        next_cursor: listing
            .metadata
            .next_cursor
            .filter(|cursor| !cursor.is_empty()),
    })
}

fn candidate(server: Server) -> McpCandidate {
    let origin = McpOrigin::Registry {
        name: server.name.clone(),
        version: server.version.clone(),
        repository: server.repository.as_ref().and_then(|r| r.url.clone()),
    };
    let name = suggest(&server.name);
    let options = server
        .remotes
        .iter()
        .map(|remote| remote_option(remote, &name, &origin))
        .chain(
            server
                .packages
                .iter()
                .map(|package| package_option(package, &name, &origin)),
        )
        .collect();
    McpCandidate {
        title: server.title,
        description: server.description,
        version: server.version,
        repository: server.repository.and_then(|r| r.url),
        website: server.website_url,
        name: server.name,
        options,
    }
}

/// A name for a definition from the registry's, which is `owner/server`.
fn suggest(registry_name: &str) -> String {
    let last = registry_name.rsplit('/').next().unwrap_or(registry_name);
    let mut name: String = last
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    name = name.trim_matches('-').chars().take(mcp::NAME_MAX).collect();
    if mcp::name_problem(&name).is_some() {
        "server".into()
    } else {
        name
    }
}

fn field(input: &Input) -> McpField {
    McpField {
        name: input.name.clone(),
        description: input.description.clone(),
        required: input.required,
        secret: input.secret,
        default: input.default.clone().or_else(|| literal(&input.value)),
    }
}

/// A value with nothing to fill in.
fn literal(value: &Option<String>) -> Option<String> {
    value.clone().filter(|value| !value.contains('{'))
}

/// The entries of a draft: every secret, and what is required or has a value.
fn entries(inputs: &[Input]) -> Vec<McpEntry> {
    inputs
        .iter()
        .filter_map(|input| {
            let value = if input.secret {
                McpValue::Secret
            } else {
                let value = literal(&input.value).or_else(|| input.default.clone());
                if value.is_none() && !input.required {
                    return None;
                }
                McpValue::Plain {
                    value: value.unwrap_or_default(),
                }
            };
            Some(McpEntry {
                name: input.name.clone(),
                value,
            })
        })
        .collect()
}

fn remote_option(remote: &Remote, name: &str, origin: &McpOrigin) -> McpOption {
    let unsupported = if remote.transport != "streamable-http" {
        Some(format!(
            "{} servers are not supported; only streamable HTTP",
            remote.transport
        ))
    } else if remote.url.contains('{') {
        Some("The address has variables to fill in".into())
    } else {
        mcp::url_problem(&remote.url)
    };
    McpOption {
        source: McpOptionSource::Remote {
            transport: remote.transport.clone(),
        },
        target: remote.url.clone(),
        version: None,
        fields: remote.headers.iter().map(field).collect(),
        draft: unsupported.is_none().then(|| McpDraft {
            name: name.to_owned(),
            transport: McpTransport::Remote {
                url: remote.url.clone(),
                headers: entries(&remote.headers),
            },
            origin: origin.clone(),
        }),
        unsupported,
    }
}

/// The words of an argument, or why it cannot be given.
fn argument(argument: &Argument) -> Result<Vec<String>, String> {
    let value = match &argument.value {
        Some(value) if value.contains('{') => {
            return Err("An argument has a value to fill in".into());
        }
        other => other.clone(),
    };
    match (argument.kind.as_str(), &argument.name, value) {
        ("positional", _, Some(value)) => Ok(vec![value]),
        ("named", Some(name), Some(value)) => Ok(vec![name.clone(), value]),
        ("named", Some(name), None) if argument.required => Ok(vec![name.clone()]),
        (_, _, None) if !argument.required => Ok(vec![]),
        _ => Err("An argument needs a value that the registry does not give".into()),
    }
}

fn arguments(list: &[Argument]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for item in list {
        out.extend(argument(item)?);
    }
    Ok(out)
}

fn package_option(package: &Package, name: &str, origin: &McpOrigin) -> McpOption {
    let result = package_command(package);
    let (draft, unsupported) = match result {
        Ok((command, args)) => (
            Some(McpDraft {
                name: name.to_owned(),
                transport: McpTransport::Stdio {
                    command,
                    args,
                    env: entries(&package.environment_variables),
                },
                origin: origin.clone(),
            }),
            None,
        ),
        Err(why) => (None, Some(why)),
    };
    McpOption {
        source: McpOptionSource::Package {
            registry_type: package.registry_type.clone(),
        },
        target: package.identifier.clone(),
        version: package.version.clone(),
        fields: package.environment_variables.iter().map(field).collect(),
        draft,
        unsupported,
    }
}

/// The command a package is run with, or why it cannot be.
fn package_command(package: &Package) -> Result<(String, Vec<String>), String> {
    if package
        .transport
        .as_ref()
        .is_some_and(|t| t.kind != "stdio")
    {
        return Err("Only packages that speak over standard input are supported".into());
    }
    let runtime = arguments(&package.runtime_arguments)?;
    let rest = arguments(&package.package_arguments)?;
    let versioned = |joiner: &str| match package.version.as_deref().filter(|v| !v.is_empty()) {
        Some(version) => format!("{}{joiner}{version}", package.identifier),
        None => package.identifier.clone(),
    };
    match package.registry_type.as_str() {
        "npm" => {
            let mut args = runtime;
            if !args.iter().any(|arg| arg == "-y" || arg == "--yes") {
                args.insert(0, "-y".into());
            }
            args.push(versioned("@"));
            args.extend(rest);
            Ok(("npx".into(), args))
        }
        "pypi" => {
            let mut args = runtime;
            args.push(versioned("=="));
            args.extend(rest);
            Ok(("uvx".into(), args))
        }
        "oci" => {
            let mut args: Vec<String> = ["run", "-i", "--rm"].map(String::from).into();
            args.extend(runtime);
            // The variables are passed through from docker's own environment.
            for variable in &package.environment_variables {
                if variable.secret
                    || variable.required
                    || variable.value.is_some()
                    || variable.default.is_some()
                {
                    args.extend(["-e".into(), variable.name.clone()]);
                }
            }
            args.push(package.identifier.clone());
            args.extend(rest);
            Ok(("docker".into(), args))
        }
        other => Err(format!("{other} packages are not supported")),
    }
}

/// Fetch with curl, bounded in time and in the bytes read.
pub(crate) fn curl(url: &str) -> Result<Reply, FetchError> {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--globoff",
            "--silent",
            "--max-time",
            TIMEOUT_SECONDS,
            "--header",
            "Accept: application/json",
            "--write-out",
            "\n%{http_code}",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FetchError::Offline)?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(FetchError::Offline)?
        .take(MAX_BYTES as u64 + 16)
        .read_to_end(&mut bytes);
    if bytes.len() > MAX_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return Err(FetchError::TooLarge);
    }
    let done = child.wait().map_err(|_| FetchError::Offline)?;
    if read.is_err() {
        return Err(FetchError::Offline);
    }
    if !done.success() {
        return Err(if done.code() == Some(28) {
            FetchError::Timeout
        } else {
            FetchError::Offline
        });
    }
    reply_of(bytes).ok_or(FetchError::Offline)
}

/// The body and the status curl wrote after it.
fn reply_of(mut bytes: Vec<u8>) -> Option<Reply> {
    let cut = bytes.iter().rposition(|byte| *byte == b'\n')?;
    let status = std::str::from_utf8(&bytes[cut + 1..])
        .ok()?
        .trim()
        .parse()
        .ok()?;
    bytes.truncate(cut);
    Some(Reply {
        status,
        body: bytes,
    })
}

#[cfg(test)]
mod tests;
