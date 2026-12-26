//! The sign-in of a bot's connectors: the OAuth client the user registered,
//! the tokens it was given, and the access token handed to the agent's MCP
//! client when its server asks. All of it is kept in a private file of the
//! work host's data; none of it is ever put in a launch, a prompt or a log.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tsumugi_model::connector::{self, Connector, REDIRECT_URI, Server};

pub(crate) mod approval;
pub(crate) mod proxy;
pub(crate) mod remote;

/// How long before its end an access token is renewed, in milliseconds.
const RENEW_BEFORE_MS: u64 = 60_000;

/// The folder the work host keeps connector sign-ins in.
pub(crate) fn root() -> PathBuf {
    crate::paths::data_dir().join("connectors")
}

pub(crate) fn file(dir: &Path, bot: &str, connector: &str) -> PathBuf {
    dir.join(bot).join(format!("{connector}.json"))
}

#[derive(Default, Serialize, Deserialize)]
struct Credentials {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<tsumugi_protocol::McpOAuthReview>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    rejected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tokens: Option<Tokens>,
    /// A login begun and not finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
}

#[derive(Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    /// When the access token ends, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at_ms: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    state: String,
    verifier: String,
}

fn load(dir: &Path, bot: &str, connector: &str) -> Credentials {
    std::fs::read(file(dir, bot, connector))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(crate) fn save(
    dir: &Path,
    bot: &str,
    connector: &str,
    kept: &impl Serialize,
) -> Result<(), String> {
    let path = file(dir, bot, connector);
    if let Some(parent) = path.parent() {
        private_dir(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(kept).map_err(|e| e.to_string())?;
    tsumugi_sys::fs::replace(path, bytes, 0o600).map_err(|e| e.to_string())
}

pub(crate) fn private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // The folder is as private as the file.
    tsumugi_sys::fs::set_mode(dir, 0o700).map_err(|e| e.to_string())
}

/// Hold the one lock of a bot's connector until the returned file is
/// dropped. Whoever reads the credentials to change them takes it first and
/// reads them after: a renewal spends a refresh token that Slack voids, so
/// two that began from the same file would leave the one finishing last
/// holding a dead token. The lock is a file of its own, as the credentials
/// are replaced whole and a lock on them would not outlive the replacing.
pub(crate) fn locked(dir: &Path, bot: &str, connector: &str) -> Result<std::fs::File, String> {
    use tsumugi_sys::fs::OpenOptionsExt;
    let path = file(dir, bot, connector).with_extension("lock");
    if let Some(parent) = path.parent() {
        private_dir(parent)?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}

/// Forget everything kept for the bot of `bot`: its connectors' client and
/// tokens.
pub(crate) fn forget_bot(dir: &Path, bot: &str) {
    if bot.is_empty() || bot.contains(['/', '\\']) || bot == ".." {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(dir.join(bot))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "cannot remove the bot's connector sign-ins");
    }
}

/// What is set up of one connector of one bot, for a listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) client: bool,
    pub(crate) signed_in: bool,
}

pub(crate) fn status(dir: &Path, bot: &str, connector: &str) -> Status {
    let kept = load(dir, bot, connector);
    Status {
        client: kept.client_id.is_some() && kept.client_secret.is_some(),
        signed_in: kept.tokens.is_some(),
    }
}

/// Keep the OAuth client the user registered. A new client voids the tokens
/// the old one was given.
pub(crate) fn set_client(
    dir: &Path,
    bot: &str,
    connector: &str,
    id: &str,
    secret: &str,
) -> Result<(), String> {
    let (id, secret) = (id.trim(), secret.trim());
    if id.is_empty() || secret.is_empty() {
        return Err("A client needs an id and a secret".into());
    }
    let _lock = locked(dir, bot, connector)?;
    save(
        dir,
        bot,
        connector,
        &Credentials {
            client_id: Some(id.to_owned()),
            client_secret: Some(secret.to_owned()),
            ..Default::default()
        },
    )
}

/// Forget the tokens, keeping the client.
pub(crate) fn sign_out(dir: &Path, bot: &str, connector: &str) -> Result<(), String> {
    let _lock = locked(dir, bot, connector)?;
    let mut kept = load(dir, bot, connector);
    kept.tokens = None;
    kept.pending = None;
    save(dir, bot, connector, &kept)
}

impl Credentials {
    fn begin<'a>(
        &mut self,
        client: String,
        extra: impl IntoIterator<Item = (&'a str, String)>,
    ) -> String {
        let random = || format!("{}{}", SessionIdText::new(), SessionIdText::new());
        let (state, verifier) = (random(), random());
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        let mut query = vec![
            ("response_type", "code".to_owned()),
            ("client_id", client),
            ("redirect_uri", REDIRECT_URI.to_owned()),
            ("state", state.clone()),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256".to_owned()),
        ];
        query.extend(extra);
        let query = query
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        self.pending = Some(Pending { state, verifier });
        query
    }
    fn client_fields<'a>(&'a self, fields: &mut Vec<(&'a str, &'a str)>) {
        fields.push(("client_id", self.client_id.as_deref().unwrap_or_default()));
        if let Some(secret) = &self.client_secret {
            fields.push(("client_secret", secret));
        }
        if let Some(review) = &self.remote {
            fields.push(("resource", &review.resource));
        }
    }
    fn exchange(
        &mut self,
        redirected: &str,
        endpoint: &str,
        now_ms: u64,
        post: &dyn Fn(&str, &str) -> Result<String, String>,
    ) -> Result<(), String> {
        let Some(pending) = self.pending.take() else {
            return Err("No login is under way: start the sign-in first".into());
        };
        let query = redirected
            .trim()
            .split_once('?')
            .map_or("", |(_, query)| query.split('#').next().unwrap_or(""));
        let param = |name: &str| {
            query.split('&').find_map(|pair| {
                let (key, value) = pair.split_once('=')?;
                (key == name).then(|| decode(value))
            })
        };
        if let Some(error) = param("error") {
            return Err(format!("The service refused the login: {error}"));
        }
        if param("state").as_deref() != Some(pending.state.as_str()) {
            return Err(
                "That address does not belong to this login: start the sign-in again".into(),
            );
        }
        let code = param("code").ok_or("That address carries no code")?;
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT_URI),
            ("code_verifier", &pending.verifier),
        ];
        self.client_fields(&mut fields);
        let body = form(&fields);
        self.tokens = Some(tokens_of(&post(endpoint, &body)?, None, now_ms)?);
        Ok(())
    }
    fn renew(
        &mut self,
        refresh: String,
        endpoint: &str,
        now_ms: u64,
        post: &dyn Fn(&str, &str) -> Result<String, String>,
    ) -> Result<String, String> {
        let mut fields = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
        ];
        self.client_fields(&mut fields);
        let body = form(&fields);
        let renewed = tokens_of(&post(endpoint, &body)?, Some(refresh), now_ms)?;
        let access = renewed.access_token.clone();
        self.tokens = Some(renewed);
        Ok(access)
    }
}
/// The address the user opens to let the bot into their account, which
/// begins a login. It carries the client's id, never its secret.
pub(crate) fn login_url(dir: &Path, bot: &str, found: &Connector) -> Result<String, String> {
    let _lock = locked(dir, bot, found.id)?;
    let mut kept = load(dir, bot, found.id);
    let Some(client) = kept
        .client_id
        .clone()
        .filter(|_| kept.client_secret.is_some())
    else {
        return Err(format!(
            "Give {} an OAuth client first (in the bot sheet, or with `tsumugi bot connector client <bot> {} --client-id <id> < secret`)",
            found.label, found.id
        ));
    };
    let extra = std::iter::once((found.oauth.scope_param, found.scope()))
        .chain(found.oauth.extra.iter().map(|(k, v)| (*k, (*v).to_owned())));
    let query = kept.begin(client, extra);
    save(dir, bot, found.id, &kept)?;
    Ok(format!("{}?{query}", found.oauth.authorize_url))
}

/// Finish the login `login_url` began, from the address the browser ended
/// on, by exchanging its code for tokens. `post` sends a form to an address
/// and answers with the reply's body.
pub(crate) fn finish_login(
    dir: &Path,
    bot: &str,
    found: &Connector,
    redirected: &str,
    now_ms: u64,
    post: &dyn Fn(&str, &str) -> Result<String, String>,
) -> Result<(), String> {
    let _lock = locked(dir, bot, found.id)?;
    let mut kept = load(dir, bot, found.id);
    kept.exchange(redirected, found.oauth.token_url, now_ms, post)?;
    save(dir, bot, found.id, &kept)
}

fn ending(tokens: &Tokens, now_ms: u64) -> bool {
    tokens
        .expires_at_ms
        .is_some_and(|end| now_ms.saturating_add(RENEW_BEFORE_MS) >= end)
}

/// The access token to give the connector's server now, renewed first when
/// it is about to end.
pub(crate) fn access_token(
    dir: &Path,
    bot: &str,
    found: &Connector,
    now_ms: u64,
    post: &dyn Fn(&str, &str) -> Result<String, String>,
) -> Result<String, String> {
    let signed_out = || {
        format!(
            "{} is not signed in: run `tsumugi bot connector login <bot> {}`",
            found.label, found.id
        )
    };
    match load(dir, bot, found.id).tokens {
        None => return Err(signed_out()),
        Some(tokens) if !ending(&tokens, now_ms) => return Ok(tokens.access_token),
        Some(_) => {}
    }
    // Another session may have renewed while this one waited for the lock.
    let _lock = locked(dir, bot, found.id)?;
    let mut kept = load(dir, bot, found.id);
    let Some(tokens) = &kept.tokens else {
        return Err(signed_out());
    };
    if !ending(tokens, now_ms) {
        return Ok(tokens.access_token.clone());
    }
    let Some(refresh) = tokens.refresh_token.clone() else {
        return Err(format!(
            "{}'s sign-in ended: run `tsumugi bot connector login <bot> {}` again",
            found.label, found.id
        ));
    };
    let access = kept.renew(refresh, found.oauth.token_url, now_ms, post)?;
    save(dir, bot, found.id, &kept)?;
    Ok(access)
}

/// The servers of the connectors of `ids` that the catalog knows, with the
/// connector each belongs to.
fn servers_of(ids: &[String]) -> impl Iterator<Item = (&'static Connector, &'static Server)> {
    ids.iter()
        .filter_map(|id| connector::find(id))
        .flat_map(|found| found.servers.iter().map(move |server| (found, server)))
}

/// How long an agent that allows it lets a connector's tool call take, in
/// seconds: a call that waits for the user's approval lasts as long as they
/// take to answer.
pub(crate) const TOOL_SECONDS: u64 = 900;

/// How much sooner than the agent's limit the proxy gives up on an approval,
/// so the agent is given a result and not a timeout.
const SPARE_SECONDS: u64 = 60;

/// How long a proxy waits for the user's answer at most, for the agents whose
/// limit on a tool call [`TOOL_SECONDS`] raises.
pub(crate) const PATIENCE_SECONDS: u64 = TOOL_SECONDS - SPARE_SECONDS;

/// The environment Claude Code is started with besides its own, so that its
/// calls of a connector's server last as long as an approval can.
pub(crate) fn claude_env() -> (String, String) {
    ("MCP_TOOL_TIMEOUT".into(), (TOOL_SECONDS * 1000).to_string())
}

/// The arguments of `tsumugi` that run the proxy of the server `server` of
/// `connector` for the bot `bot`, whose sign-ins `dir` keeps.
fn proxy_args(bot: &str, connector: &str, server: &str, dir: &Path) -> Vec<String> {
    [
        "bot",
        "connector",
        "proxy",
        bot,
        connector,
        server,
        "--root",
        &dir.to_string_lossy(),
        "--patience",
        &PATIENCE_SECONDS.to_string(),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The arguments that give a Codex session the servers of `connectors` of
/// the bot of `bot`, each a local server, `program`'s proxy, so that the
/// token is asked for with every request and the service's approvals are
/// answered. Codex starts it with an environment cut down to what it is told
/// to keep, so the session's credential is named among those, and its limit
/// on a tool call is raised. No secret or token is in the launch.
pub(crate) fn codex_args(
    program: &Path,
    dir: &Path,
    bot: &str,
    connectors: &[String],
) -> Vec<String> {
    servers_of(connectors)
        .flat_map(|(found, server)| {
            let name = server.name;
            [
                format!("mcp_servers.{name}.command={}", json!(program)),
                format!(
                    "mcp_servers.{name}.args={}",
                    json!(proxy_args(bot, found.id, name, dir))
                ),
                format!(
                    "mcp_servers.{name}.env_vars={}",
                    json!(crate::delegation::launch::CODEX_ENV_VARS)
                ),
                format!("mcp_servers.{name}.tool_timeout_sec={TOOL_SECONDS}"),
            ]
        })
        .flat_map(|value| ["-c".to_owned(), value])
        .collect()
}

/// The arguments that give an OpenCode session the servers of `connectors`
/// of the bot of `bot`, each a local one, `program`'s proxy, which asks for
/// the token with every request, so none is in the launch, and answers the
/// service's approvals; and a longer limit on a call of any server.
pub(crate) fn opencode_args(
    program: &Path,
    dir: &Path,
    bot: &str,
    connectors: &[String],
) -> Vec<String> {
    let servers: serde_json::Map<String, serde_json::Value> = servers_of(connectors)
        .map(|(found, server)| {
            let mut command = vec![json!(program)];
            command.extend(
                proxy_args(bot, found.id, server.name, dir)
                    .into_iter()
                    .map(serde_json::Value::from),
            );
            (
                server.name.to_owned(),
                json!({"type": "local", "command": command, "codemode": false}),
            )
        })
        .collect();
    if servers.is_empty() {
        return Vec::new();
    }
    tsumugi_agents::opencode::config_args(json!({
        "mcp": {"servers": servers},
        "experimental": {"mcp_timeout": TOOL_SECONDS * 1000},
    }))
}

/// The arguments that give a Claude Code session the servers of `connectors`
/// of the bot of `bot`, each a local one, `program`'s proxy. A session of
/// Tsumugi (`delegated`) hands the proxy its credential, which Claude Code
/// would not pass on; no secret or token is in the launch. None when the bot
/// has no connector.
pub(crate) fn claude_args(
    program: &Path,
    dir: &Path,
    bot: &str,
    connectors: &[String],
    delegated: bool,
) -> Vec<String> {
    use crate::delegation::launch::{ROOT_ENV, TOKEN_ENV};
    let mut servers = serde_json::Map::new();
    for (found, server) in servers_of(connectors) {
        let mut entry = json!({
            "type": "stdio",
            "command": program,
            "args": proxy_args(bot, found.id, server.name, dir),
        });
        if delegated {
            entry["env"] = json!({
                TOKEN_ENV: format!("${{{TOKEN_ENV}}}"),
                ROOT_ENV: format!("${{{ROOT_ENV}}}"),
            });
        }
        servers.insert(server.name.to_owned(), entry);
    }
    if servers.is_empty() {
        return Vec::new();
    }
    // The `=` form keeps the variadic flag from taking what follows it.
    vec![format!(
        "--mcp-config={}",
        serde_json::json!({"mcpServers": servers})
    )]
}

/// The headers an MCP client sends to the connector's server, as the JSON
/// object Claude Code's headers helper prints.
pub(crate) fn headers(token: &str) -> String {
    serde_json::json!({"Authorization": format!("Bearer {token}")}).to_string()
}

/// What `tsumugi bot connector headers` prints for the bot of `bot` and the
/// connector `connector`, from the sign-ins kept in `dir` or, without one,
/// where this host keeps them.
pub(crate) fn headers_for(
    bot: &str,
    connector: &str,
    dir: Option<&Path>,
) -> Result<String, String> {
    let found = connector::find(connector).ok_or("No such connector")?;
    let token = access_token(
        &dir.map_or_else(root, Path::to_path_buf),
        bot,
        found,
        tsumugi_model::time::now_ms(),
        &post_form,
    )?;
    Ok(headers(&token))
}

/// Whom a proxy serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whom<'a> {
    /// The bot, the connector and the server named by the agent's launch.
    Bot {
        bot: &'a str,
        connector: &'a str,
        server: &'a str,
    },
    /// The server named, for whichever bot the session this runs in is the
    /// Home Chat of, if that bot has its connector on. It stays disconnected for
    /// any other. An agent that cannot be launched with servers of one run
    /// declares every server of the catalog for all its sessions.
    Session { server: &'a str },
}

/// `tsumugi bot connector proxy`: carry an agent's MCP messages from standard
/// input to the server it names of the catalog and its replies to standard
/// output, until the agent closes its end, and ask the user for the
/// approvals the service wants, for as long as `patience` at most. The
/// address is the catalog's, never one the agent names, so the token goes
/// nowhere else.
pub(crate) fn serve_proxy(
    whom: Whom,
    dir: Option<&Path>,
    patience: Option<std::time::Duration>,
) -> Result<(), String> {
    let (found, server) = match whom {
        Whom::Bot {
            connector, server, ..
        } => {
            let found = connector::find(connector).ok_or("No such connector")?;
            let server = found
                .servers
                .iter()
                .find(|known| known.name == server)
                .ok_or("No such server")?;
            (found, server)
        }
        Whom::Session { server } => servers_named(server).ok_or("No such server")?,
    };
    let host = approval::Host::of_session();
    let bot = match whom {
        Whom::Bot { bot, .. } => Some(bot.to_owned()),
        Whom::Session { .. } => {
            host.as_ref()
                .and_then(|host| host.scope().ok())
                .and_then(|scope| {
                    scope
                        .bot
                        .filter(|_| scope.connectors.iter().any(|c| c == found.id))
                })
        }
    };
    let Some(bot) = bot else {
        // Even a successful handshake without tools makes agy erase the
        // schemas another session uses for this connector.
        return Ok(());
    };
    let dir = dir.map_or_else(root, Path::to_path_buf);
    let token = || access_token(&dir, &bot, found, tsumugi_model::time::now_ms(), &post_form);
    let source = format!("{} ({})", found.label, server.name);
    let approver: &dyn approval::Approver = match &host {
        Some(host) => host,
        None => &approval::Nobody,
    };
    let mut proxy = proxy::Proxy::new(
        server.url,
        Box::new(|| token().map(|token| vec![("Authorization".into(), format!("Bearer {token}"))])),
        &source,
        approver,
        patience.unwrap_or(DEFAULT_PATIENCE),
        REFUSED,
    );
    proxy.antigravity = matches!(whom, Whom::Session { .. });
    proxy::pump(&proxy, std::io::stdin().lock(), std::io::stdout());
    Ok(())
}

/// What an agent is told when a connector's service refuses the sign-in.
pub(crate) const REFUSED: &str =
    "The service refused the sign-in: sign in again with `tsumugi bot connector login`";

/// How long an approval waits when the agent's launch does not say.
const DEFAULT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(120);

/// The server of the catalog named `name`, with its connector.
fn servers_named(name: &str) -> Option<(&'static Connector, &'static Server)> {
    connector::CATALOG
        .iter()
        .flat_map(|found| found.servers.iter().map(move |server| (found, server)))
        .find(|(_, server)| server.name == name)
}

fn tokens_of(reply: &str, kept_refresh: Option<String>, now_ms: u64) -> Result<Tokens, String> {
    let reply: serde_json::Value =
        serde_json::from_str(reply).map_err(|_| "The service's answer was not understood")?;
    let said = |key: &str| {
        reply[key]
            .as_str()
            .or_else(|| reply["authed_user"][key].as_str())
            .map(str::to_owned)
    };
    if reply["ok"] == false || reply["error"].is_string() {
        let why = said("error").unwrap_or_else(|| "unknown".into());
        return Err(format!("The service refused the sign-in: {why}"));
    }
    let access_token = said("access_token").ok_or("The service gave no access token")?;
    let lifetime = reply["expires_in"]
        .as_u64()
        .or_else(|| reply["authed_user"]["expires_in"].as_u64());
    Ok(Tokens {
        access_token,
        refresh_token: said("refresh_token").or(kept_refresh),
        expires_at_ms: lifetime.map(|seconds| now_ms.saturating_add(seconds.saturating_mul(1000))),
    })
}

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < bytes.len() => {
                let digits = std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or("");
                match u8::from_str_radix(digits, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        at += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A random lowercase hex string of 32 characters.
struct SessionIdText;

impl SessionIdText {
    #[allow(clippy::new_ret_no_self)]
    fn new() -> String {
        tsumugi_model::SessionId::new().to_string().replace('-', "")
    }
}

/// Send `body` as a form to `url` with `curl`, which reads it from its
/// standard input so that no secret is in its command line, and answer with
/// the reply's body, whatever its status: the services say why they refuse
/// in it.
pub(crate) fn post_form(url: &str, body: &str) -> Result<String, String> {
    if tsumugi_model::mcp::url_problem(url).is_some() {
        return Err("A sign-in is sent only over https".into());
    }
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--globoff",
            "--max-filesize",
            "1048576",
            "--silent",
            "--show-error",
            "--max-time",
            "30",
            "--request",
            "POST",
            "--header",
            "Content-Type: application/x-www-form-urlencoded",
            "--header",
            "Accept: application/json",
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run curl, which a sign-in needs: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("curl has no input")?
        .write_all(body.as_bytes())
        .map_err(|e| e.to_string())?;
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    if !done.status.success() {
        return Err(format!(
            "curl failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    fn slack() -> &'static Connector {
        connector::find("slack").unwrap()
    }

    /// A server that answers each request with the next of `replies`, and
    /// the bodies it was sent.
    pub(super) fn stub(replies: Vec<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        let endpoint = url.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let reply = reply.replace("$ENDPOINT", &endpoint);
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                kept.lock().unwrap().push(String::from_utf8(body).unwrap());
                let mut stream = stream;
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        (url, seen)
    }

    fn at(url: &str) -> Connector {
        let url: &'static str = Box::leak(url.to_owned().into_boxed_str());
        let found = *slack();
        Connector {
            oauth: connector::OAuth {
                token_url: url,
                ..found.oauth
            },
            ..found
        }
    }

    fn signed_in_client(dir: &Path) {
        set_client(dir, "b1", "slack", "the-client", "the-secret").unwrap();
    }

    #[test]
    fn credentials_are_kept_in_a_file_only_their_user_can_read() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let path = file(dir.path(), "b1", "slack");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: true,
                signed_in: false
            }
        );
        assert!(set_client(dir.path(), "b1", "slack", " ", "x").is_err());
    }

    #[test]
    fn a_login_address_carries_a_challenge_and_a_state_and_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        assert!(login_url(dir.path(), "b1", slack()).is_err());
        signed_in_client(dir.path());
        let address = login_url(dir.path(), "b1", slack()).unwrap();
        assert!(address.starts_with("https://slack.com/oauth/v2_user/authorize?"));
        for part in [
            "client_id=the-client",
            "code_challenge_method=S256",
            "code_challenge=",
            "state=",
            "redirect_uri=http%3A%2F%2Flocalhost%3A47293%2Fcallback",
            "search%3Aread.public%20",
        ] {
            assert!(address.contains(part), "{part} in {address}");
        }
        assert!(!address.contains("the-secret"));
        let google = login_url_for_google(dir.path());
        assert!(google.contains("access_type=offline"), "{google}");
    }

    fn login_url_for_google(dir: &Path) -> String {
        set_client(dir, "b1", "google", "g-client", "g-secret").unwrap();
        login_url(dir, "b1", connector::find("google").unwrap()).unwrap()
    }

    pub(super) fn state_of(address: &str) -> String {
        address
            .split(['?', '&'])
            .find_map(|part| part.strip_prefix("state="))
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_pasted_redirect_address_with_another_state_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        login_url(dir.path(), "b1", slack()).unwrap();
        let never = |_: &str, _: &str| -> Result<String, String> { panic!("no exchange") };
        let error = finish_login(
            dir.path(),
            "b1",
            slack(),
            "http://localhost:47293/callback?code=c&state=other",
            0,
            &never,
        )
        .unwrap_err();
        assert!(error.contains("does not belong"), "{error}");
        // The login is spent: another needs a new address.
        assert!(finish_login(dir.path(), "b1", slack(), "x?state=y", 0, &never).is_err());
    }

    #[test]
    fn a_code_is_exchanged_for_tokens_and_kept_without_the_secret_being_listed() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let (url, seen) = stub(vec![
            r#"{"ok":true,"access_token":"xoxp-1","refresh_token":"r-1","expires_in":3600}"#,
        ]);
        let found = at(&url);
        let address = login_url(dir.path(), "b1", &found).unwrap();
        let redirected = format!(
            "http://localhost:47293/callback?code=a%2Fb&state={}",
            state_of(&address)
        );
        finish_login(dir.path(), "b1", &found, &redirected, 1_000, &post_form).unwrap();
        let sent = seen.lock().unwrap()[0].clone();
        for part in [
            "grant_type=authorization_code",
            "code=a%2Fb",
            "client_secret=the-secret",
            "code_verifier=",
        ] {
            assert!(sent.contains(part), "{part} in {sent}");
        }
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: true,
                signed_in: true
            }
        );
        let token = access_token(dir.path(), "b1", &found, 2_000, &|_, _| {
            panic!("no renewal")
        });
        assert_eq!(token.unwrap(), "xoxp-1");
        sign_out(dir.path(), "b1", "slack").unwrap();
        assert!(!status(dir.path(), "b1", "slack").signed_in);
        assert!(status(dir.path(), "b1", "slack").client);
    }

    #[test]
    fn a_refusal_is_reported_without_a_token() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let (url, _) = stub(vec![r#"{"ok":false,"error":"invalid_code"}"#]);
        let found = at(&url);
        let address = login_url(dir.path(), "b1", &found).unwrap();
        let redirected = format!("x://y/?code=c&state={}", state_of(&address));
        let error = finish_login(dir.path(), "b1", &found, &redirected, 0, &post_form).unwrap_err();
        assert!(error.contains("invalid_code"), "{error}");
        assert!(!status(dir.path(), "b1", "slack").signed_in);
    }

    #[test]
    fn an_access_token_near_its_end_is_renewed_before_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let (url, seen) = stub(vec![
            r#"{"ok":true,"access_token":"old","refresh_token":"r-1","expires_in":100}"#,
            // Google's renewal leaves the refresh token out.
            r#"{"access_token":"new","expires_in":3600}"#,
            r#"{"access_token":"newer","expires_in":3600}"#,
        ]);
        let found = at(&url);
        let address = login_url(dir.path(), "b1", &found).unwrap();
        let redirected = format!("x://y/?code=c&state={}", state_of(&address));
        finish_login(dir.path(), "b1", &found, &redirected, 0, &post_form).unwrap();
        // 100 s lives, renewed a minute before its end.
        let early = access_token(dir.path(), "b1", &found, 30_000, &post_form).unwrap();
        assert_eq!(early, "old");
        let renewed = access_token(dir.path(), "b1", &found, 50_000, &post_form).unwrap();
        assert_eq!(renewed, "new");
        assert!(seen.lock().unwrap()[1].contains("refresh_token=r-1"));
        // The refresh token survived a renewal that did not repeat it.
        let later = access_token(dir.path(), "b1", &found, 4_000_000, &post_form).unwrap();
        assert_eq!(later, "newer");
        assert!(seen.lock().unwrap()[2].contains("refresh_token=r-1"));
    }

    /// A bot signed in to `found` with an access token that ends at 100 s.
    fn signed_in_briefly(dir: &Path, found: &Connector) {
        let (url, _) = stub(vec![
            r#"{"ok":true,"access_token":"old","refresh_token":"r-1","expires_in":100}"#,
        ]);
        let found = Connector {
            oauth: connector::OAuth {
                token_url: Box::leak(url.into_boxed_str()),
                ..found.oauth
            },
            ..*found
        };
        signed_in_client(dir);
        let address = login_url(dir, "b1", &found).unwrap();
        let redirected = format!("x://y/?code=c&state={}", state_of(&address));
        finish_login(dir, "b1", &found, &redirected, 0, &post_form).unwrap();
    }

    #[test]
    fn two_sessions_renewing_at_once_spend_the_refresh_token_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        signed_in_briefly(dir.path(), slack());
        // Slack's refresh token rotates: the one a renewal spends is void, so
        // a second renewal made from the file as it was would sign the bot out.
        let renewals = AtomicUsize::new(0);
        let renew = |_: &str, _: &str| -> Result<String, String> {
            renewals.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(300));
            Ok(
                r#"{"ok":true,"access_token":"new","refresh_token":"r-2","expires_in":3600}"#
                    .into(),
            )
        };
        let tokens: Vec<String> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| access_token(dir.path(), "b1", slack(), 50_000, &renew).unwrap())
                })
                .collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        assert_eq!(tokens, ["new"; 4]);
        assert_eq!(renewals.load(Ordering::SeqCst), 1);
        let kept = load(dir.path(), "b1", "slack");
        assert_eq!(kept.tokens.unwrap().refresh_token.as_deref(), Some("r-2"));
    }

    #[test]
    fn signing_out_waits_for_a_renewal_under_way_and_is_not_undone_by_it() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_briefly(dir.path(), slack());
        let renew = |_: &str, _: &str| -> Result<String, String> {
            std::thread::sleep(std::time::Duration::from_millis(400));
            Ok(
                r#"{"ok":true,"access_token":"new","refresh_token":"r-2","expires_in":3600}"#
                    .into(),
            )
        };
        std::thread::scope(|scope| {
            let renewing = scope.spawn(|| access_token(dir.path(), "b1", slack(), 50_000, &renew));
            std::thread::sleep(std::time::Duration::from_millis(100));
            sign_out(dir.path(), "b1", "slack").unwrap();
            renewing.join().unwrap().unwrap();
        });
        assert!(!status(dir.path(), "b1", "slack").signed_in);
    }

    #[test]
    fn a_connector_not_signed_in_says_how_to() {
        let dir = tempfile::tempdir().unwrap();
        let error = access_token(dir.path(), "b1", slack(), 0, &post_form).unwrap_err();
        assert!(error.contains("bot connector login"), "{error}");
    }

    #[test]
    fn the_headers_command_answers_with_a_bearer_token_and_never_prints_the_secret() {
        let said = headers("xoxp-1");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&said).unwrap(),
            serde_json::json!({"Authorization": "Bearer xoxp-1"})
        );
    }

    #[test]
    fn forgetting_a_bot_removes_its_sign_ins_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        set_client(dir.path(), "b2", "slack", "c", "s").unwrap();
        forget_bot(dir.path(), "b1");
        assert!(!status(dir.path(), "b1", "slack").client);
        assert!(status(dir.path(), "b2", "slack").client);
        forget_bot(dir.path(), "..");
        assert!(status(dir.path(), "b2", "slack").client);
    }

    #[test]
    fn a_claude_session_is_given_each_server_as_a_local_one_that_runs_the_proxy_with_its_credential_and_not_its_secret()
     {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let args = claude_args(
            Path::new("/opt/my tools/tsumugi"),
            Path::new("/data/connectors"),
            "b1",
            &["slack".into(), "google".into()],
            true,
        );
        assert_eq!(args.len(), 1);
        let json = args[0].strip_prefix("--mcp-config=").unwrap();
        let config: serde_json::Value = serde_json::from_str(json).unwrap();
        let servers = config["mcpServers"].as_object().unwrap();
        assert_eq!(servers.len(), 6, "slack and five of google's");
        assert_eq!(
            servers["google_gmail"],
            json!({
                "type": "stdio",
                "command": "/opt/my tools/tsumugi",
                "args": [
                    "bot", "connector", "proxy", "b1", "google", "google_gmail",
                    "--root", "/data/connectors", "--patience", "840"
                ],
                "env": {
                    "TSUMUGI_DELEGATION_TOKEN": "${TSUMUGI_DELEGATION_TOKEN}",
                    "TSUMUGI_DELEGATION_ROOT": "${TSUMUGI_DELEGATION_ROOT}",
                },
            })
        );
        assert!(
            !args[0].contains("https://"),
            "the proxy knows the address, the launch does not"
        );
        let saved = std::fs::read_to_string(file(dir.path(), "b1", "slack")).unwrap();
        for secret in ["the-secret", "the-client"] {
            assert!(saved.contains(secret) && !args[0].contains(secret));
        }
    }

    #[test]
    fn a_claude_session_that_is_not_one_of_tsumugi_is_not_told_to_hand_on_a_credential_it_has_not()
    {
        let args = claude_args(
            Path::new("/bin/tsumugi"),
            Path::new("/d"),
            "b1",
            &["slack".into()],
            false,
        );
        let config: serde_json::Value =
            serde_json::from_str(args[0].strip_prefix("--mcp-config=").unwrap()).unwrap();
        assert!(config["mcpServers"]["slack"].get("env").is_none());
    }

    #[test]
    fn a_session_as_a_bot_without_a_connector_is_launched_as_before() {
        let (program, dir) = (Path::new("/bin/tsumugi"), Path::new("/d"));
        assert!(claude_args(program, dir, "b1", &[], true).is_empty());
        assert!(claude_args(program, dir, "b1", &["gone".into()], true).is_empty());
        assert!(codex_args(program, dir, "b1", &["gone".into()]).is_empty());
        assert!(opencode_args(program, dir, "b1", &[]).is_empty());
    }

    #[test]
    fn a_codex_session_is_given_each_server_as_a_local_one_that_runs_the_proxy_its_credential_among_the_variables_it_keeps()
     {
        let dir = tempfile::tempdir().unwrap();
        signed_in_client(dir.path());
        let args = codex_args(
            Path::new("/opt/my tools/tsumugi"),
            Path::new("/data/my dir/connectors"),
            "b1",
            &["slack".into(), "google".into()],
        );
        // Every override is a pair of `-c` and a TOML assignment.
        assert!(args.chunks(2).all(|pair| pair[0] == "-c"), "{args:?}");
        let assigned: std::collections::BTreeMap<_, _> = args
            .chunks(2)
            .map(|pair| pair[1].split_once('=').unwrap())
            .collect();
        assert_eq!(
            assigned.len(),
            24,
            "a command, arguments, variables and a limit for each of six servers"
        );
        assert_eq!(
            assigned["mcp_servers.slack.command"],
            r#""/opt/my tools/tsumugi""#
        );
        let words: Vec<String> =
            serde_json::from_str(assigned["mcp_servers.google_gmail.args"]).unwrap();
        assert_eq!(
            words,
            [
                "bot",
                "connector",
                "proxy",
                "b1",
                "google",
                "google_gmail",
                "--root",
                "/data/my dir/connectors",
                "--patience",
                "840"
            ]
        );
        // Codex strips what it is not told to keep, the credential included.
        let variables: Vec<String> =
            serde_json::from_str(assigned["mcp_servers.slack.env_vars"]).unwrap();
        for name in ["TSUMUGI_DELEGATION_TOKEN", "TSUMUGI_DELEGATION_ROOT"] {
            assert!(variables.iter().any(|kept| kept == name), "{name}");
        }
        // A call that waits for an approval outlasts Codex's own minute.
        assert_eq!(assigned["mcp_servers.google_drive.tool_timeout_sec"], "900");
        assert!(
            assigned
                .values()
                .all(|value| value.parse::<toml::Value>().is_ok())
        );
        assert!(!args.join(" ").contains("the-secret"));
        assert!(!args.join(" ").contains("https://"));
        assert!(!args.join(" ").contains("http_headers_helper"));
    }

    #[test]
    fn an_opencode_session_is_given_each_server_as_a_local_one_that_runs_the_proxy_and_a_longer_limit()
     {
        let args = opencode_args(
            Path::new("/bin/tsumugi"),
            Path::new("/d"),
            "b1",
            &["google".into()],
        );
        assert_eq!(args[0], "--tsumugi-config");
        let config: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        let servers = config["mcp"]["servers"].as_object().unwrap();
        assert_eq!(servers.len(), 5);
        assert_eq!(
            servers["google_gmail"],
            json!({
                "type": "local",
                "command": [
                    "/bin/tsumugi", "bot", "connector", "proxy", "b1", "google", "google_gmail",
                    "--root", "/d", "--patience", "840"
                ],
                "codemode": false,
            })
        );
        assert_eq!(config["experimental"]["mcp_timeout"], 900_000);
        assert!(
            !args[1].contains("https://"),
            "the proxy knows the address, the launch does not"
        );
    }

    #[test]
    fn claude_code_is_let_a_connector_call_last_as_long_as_an_approval_can_wait() {
        let (name, value) = claude_env();
        assert_eq!(name, "MCP_TOOL_TIMEOUT");
        let limit: u64 = value.parse().unwrap();
        assert!(limit > PATIENCE_SECONDS * 1000, "the proxy gives up first");
    }

    #[test]
    fn the_proxy_goes_only_to_the_servers_of_the_catalog() {
        let unknown = serve_proxy(
            Whom::Bot {
                bot: "b1",
                connector: "slack",
                server: "elsewhere",
            },
            Some(Path::new("/d")),
            None,
        );
        assert_eq!(unknown, Err("No such server".into()));
        let gone = Whom::Bot {
            bot: "b1",
            connector: "gone",
            server: "slack",
        };
        assert!(serve_proxy(gone, None, None).is_err());
        let session = Whom::Session {
            server: "elsewhere",
        };
        assert_eq!(
            serve_proxy(session, None, None),
            Err("No such server".into())
        );
    }

    #[test]
    fn percent_coding_round_trips() {
        for text in ["a b/c?d&e=f", "日本語", "plain-._~"] {
            assert_eq!(decode(&encode(text)), text);
        }
        assert_eq!(decode("a+b%2"), "a b%2");
    }
}
