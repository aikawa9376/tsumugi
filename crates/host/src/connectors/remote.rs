//! OAuth for user-defined servers. A reviewed set of endpoints replaces
//! the fixed connector catalog. Never relay provider error bodies to clients.
use super::*;
use crate::mcp_servers;
use tsumugi_model::mcp::{McpTransport, url_problem};
use tsumugi_protocol::{
    Answer, McpOAuthAction as Action, McpOAuthConfig as Config, McpOAuthReview as Review,
    McpOAuthStatus as Status,
};

#[cfg(test)]
mod tests;

fn key(id: &str) -> String {
    mcp_servers::hex(&Sha256::digest(id.as_bytes()))
}

fn endpoint(url: &str) -> Result<(), String> {
    if url_problem(url).is_some() || url.contains(['#', '\\', '"']) {
        return Err("Use an HTTPS OAuth endpoint or HTTP on loopback".into());
    }
    Ok(())
}

fn metadata(url: &str, kind: &str) -> Result<serde_json::Value, String> {
    endpoint(url)?;
    let base = url.split('?').next().unwrap_or(url);
    let start = base.find("://").unwrap() + 3;
    let (origin, path) = base.split_at(base[start..].find('/').map_or(base.len(), |i| i + start));
    let root = format!("{origin}/.well-known/{kind}");
    let mut locations = vec![format!("{root}{path}")];
    if !path.is_empty() && kind == "oauth-protected-resource" {
        locations.push(root);
    }
    for location in locations {
        if let Ok(reply) = mcp_servers::registry::curl(&location)
            && reply.status == 200
            && let Ok(value) = serde_json::from_slice(&reply.body)
        {
            return Ok(value);
        }
    }
    Err("OAuth discovery failed. Enter the authorization and token endpoints manually.".into())
}

fn discover(resource: &str, c: &mut Config) -> Result<(), String> {
    if c.authorize.is_empty() && c.token.is_empty() {
        if c.issuer.is_empty() {
            let doc = metadata(resource, "oauth-protected-resource")?;
            if doc["resource"].as_str() != Some(resource) {
                return Err("The OAuth metadata names another resource".into());
            }
            c.issuer = doc["authorization_servers"][0]
                .as_str()
                .ok_or("No authorization server. Enter an issuer.")?
                .into();
        }
        let doc = metadata(&c.issuer, "oauth-authorization-server")?;
        if doc["issuer"].as_str() != Some(&c.issuer) {
            return Err("OAuth issuer mismatch".into());
        }
        if doc["code_challenge_methods_supported"]
            .as_array()
            .is_some_and(|methods| !methods.iter().any(|method| method == "S256"))
        {
            return Err("The issuer does not support S256 PKCE".into());
        }
        c.authorize = doc["authorization_endpoint"]
            .as_str()
            .unwrap_or_default()
            .into();
        c.token = doc["token_endpoint"].as_str().unwrap_or_default().into();
        c.registration = doc["registration_endpoint"]
            .as_str()
            .unwrap_or_default()
            .into();
    }
    endpoint(&c.authorize)?;
    endpoint(&c.token)?;
    if c.client_id.is_empty() {
        if c.registration.is_empty() {
            return Err("No automatic registration. Enter a registered Client ID.".into());
        }
        endpoint(&c.registration)?;
    }
    Ok(())
}

fn register(url: &str) -> Result<(String, Option<String>), String> {
    let body = json!({"client_name":"Tsumugi","redirect_uris":[REDIRECT_URI],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none"});
    let error = "Registration failed. Enter a registered Client ID.";
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
    let reply = Command::new("curl")
        .args([
            "-q",
            "--globoff",
            "--silent",
            "--fail",
            "--max-time",
            "10",
            "--max-filesize",
            "1048576",
            "--json",
            &body.to_string(),
            url,
        ])
        .output()
        .map_err(|_| error)?;
    if !reply.status.success() {
        return Err(error.into());
    }
    let data: serde_json::Value = serde_json::from_slice(&reply.stdout).map_err(|_| error)?;
    Ok((
        data["client_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(error)?
            .into(),
        data["client_secret"].as_str().map(str::to_owned),
    ))
}

fn review(id: &str, resource: &str, config: Config) -> Review {
    let bytes = serde_json::to_vec(&(id, resource, &config)).unwrap_or_default();
    Review {
        resource: resource.into(),
        config,
        fingerprint: mcp_servers::hex(&Sha256::digest(bytes)),
    }
}

fn same_client(a: &Config, b: &Config) -> bool {
    a.client_id == b.client_id
        && a.issuer == b.issuer
        && a.authorize == b.authorize
        && a.token == b.token
        && a.registration == b.registration
}

fn read(dir: &Path, key: &str) -> Result<Credentials, String> {
    match std::fs::read(file(dir, "oauth", key)) {
        Ok(data) => {
            serde_json::from_slice(&data).map_err(|_| "Cannot read the OAuth sign-in".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(_) => Err("Cannot read the OAuth sign-in".into()),
    }
}

pub(crate) fn forget(dir: &Path, id: &str) -> Result<(), String> {
    let key = key(id);
    let path = file(dir, "oauth", &key);
    if path
        .try_exists()
        .map_err(|_| "Cannot read OAuth credentials")?
    {
        let _lock = locked(dir, "oauth", &key)?;
        std::fs::remove_file(path).map_err(|_| "Cannot forget OAuth credentials")?;
    }
    Ok(())
}

pub(crate) fn answer(dir: &Path, id: &str, action: Action) -> Result<Answer, String> {
    let _servers = mcp_servers::locked(dir, false)?;
    let server = mcp_servers::definition(dir, id)?;
    let McpTransport::Remote { url, headers } = &server.transport else {
        return Err("Only remote servers support OAuth".into());
    };
    let key = key(id);
    let _lock = locked(dir, "oauth", &key)?;
    let mut kept = read(dir, &key)?;
    if kept.remote.as_ref().is_some_and(|r| r.resource != *url) {
        kept = Credentials::default();
    }
    let old = kept
        .remote
        .clone()
        .unwrap_or_else(|| review(id, url, Config::default()));
    let now = tsumugi_model::time::now_ms();
    let status = |kept: &Credentials, r: Review| {
        let needs_login = kept.rejected
            || kept
                .tokens
                .as_ref()
                .is_some_and(|t| t.refresh_token.is_none() && ending(t, now));
        Ok(Answer::McpOAuth(Box::new(Status {
            signed_in: kept.tokens.is_some() && !needs_login,
            needs_login,
            secret_set: kept.client_secret.is_some() && same_client(&old.config, &r.config),
            review: r,
        })))
    };
    if !matches!(action, Action::Status | Action::SignOut) {
        if !server.enabled || server.reviewed.as_deref() != Some(&mcp_servers::fingerprint(&server))
        {
            return Err("Enable and confirm the server before signing in".into());
        }
        if headers
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case("authorization"))
        {
            return Err("Remove the static Authorization header before signing in".into());
        }
    }
    match action {
        Action::Status => return status(&kept, old.clone()),
        Action::Review { mut config } => {
            discover(url, &mut config)?;
            return status(&kept, review(id, url, config));
        }
        Action::Start {
            review: r,
            client_secret,
        } => {
            let mut config = r.config.clone();
            discover(url, &mut config)?;
            if r != review(id, url, config.clone()) {
                return Err("Authorization details changed. Review them again.".into());
            }
            let secret = if config.client_id.is_empty() {
                if client_secret.is_some() {
                    return Err("A client secret needs a Client ID".into());
                }
                let (client, secret) = register(&config.registration)?;
                config.client_id = client;
                secret
            } else {
                client_secret.map(|s| s.expose().to_owned()).or_else(|| {
                    same_client(&old.config, &config)
                        .then(|| kept.client_secret.take())
                        .flatten()
                })
            };
            kept = Credentials {
                client_id: Some(config.client_id.clone()),
                client_secret: secret,
                remote: Some(review(id, url, config.clone())),
                ..Default::default()
            };
            let mut extra = vec![("resource", url.clone())];
            if !config.scopes.is_empty() {
                extra.push(("scope", config.scopes));
            }
            let query = kept.begin(config.client_id, extra);
            save(dir, "oauth", &key, &kept)?;
            let sep = if config.authorize.contains('?') {
                '&'
            } else {
                '?'
            };
            return Ok(Answer::McpOAuthLogin {
                authorize_url: format!("{}{sep}{query}", config.authorize),
                redirect_uri: REDIRECT_URI.into(),
            });
        }
        Action::Finish { redirected } => {
            if !redirected
                .expose()
                .trim()
                .starts_with(&format!("{REDIRECT_URI}?"))
            {
                return Err("Paste the complete redirect URL".into());
            }
            kept.exchange(redirected.expose(), &old.config.token, now, &post_form)
                .map_err(|_| "Sign-in failed. Check the redirect URL or sign in again.")?;
        }
        Action::SignOut => {
            kept.pending = None;
            kept.tokens = None;
            kept.rejected = false;
        }
    }
    save(dir, "oauth", &key, &kept)?;
    status(&kept, old.clone())
}

pub(crate) fn headers<'a>(
    dir: &'a Path,
    id: &str,
    url: &'a str,
    pairs: Vec<(String, String)>,
) -> proxy::Headers<'a> {
    let key = key(id);
    Box::new(move || {
        let mut headers = pairs.clone();
        if !file(dir, "oauth", &key)
            .try_exists()
            .map_err(|_| "Cannot read OAuth credentials")?
        {
            return Ok(headers);
        }
        let _lock = locked(dir, "oauth", &key)?;
        let mut kept = read(dir, &key)?;
        let Some(r) = kept.remote.clone() else {
            return Ok(headers);
        };
        if r.resource != url {
            return Err("The server changed. Start another session.".into());
        }
        let error = "Sign in again in MCP servers";
        let tokens = kept.tokens.as_ref().ok_or(error)?;
        let now = tsumugi_model::time::now_ms();
        let token = if ending(tokens, now) {
            let refresh = tokens.refresh_token.clone().ok_or(error)?;
            let renewed = kept.renew(refresh, &r.config.token, now, &post_form);
            kept.rejected = renewed.is_err();
            save(dir, "oauth", &key, &kept)?;
            renewed.map_err(|_| error)?
        } else {
            tokens.access_token.clone()
        };
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        headers.push(("Authorization".into(), format!("Bearer {token}")));
        Ok(headers)
    })
}
