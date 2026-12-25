use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

const LIMIT: usize = 1024 * 1024;
pub(super) const WAIT: Duration = Duration::from_secs(15);
pub(super) const OPEN: &str = "https://slack.com/api/apps.connections.open";
pub(super) const POST: &str = "https://slack.com/api/chat.postMessage";

#[derive(Debug)]
pub(super) enum Failure {
    Auth,
    Retry,
    Storage,
}
impl Failure {
    pub(super) fn reason(&self) -> &'static str {
        match self {
            Self::Auth => "Slack rejected the credentials or the app does not match",
            Self::Retry => "Slack connection failed",
            Self::Storage => "Could not read or store Slack delivery state",
        }
    }
}
fn retry<T>(_: T) -> Failure {
    Failure::Retry
}
fn client() -> std::result::Result<reqwest::Client, Failure> {
    static CLIENT: std::sync::LazyLock<Option<reqwest::Client>> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .http1_only()
            .build()
            .ok()
    });
    CLIENT.as_ref().cloned().ok_or(Failure::Retry)
}

pub(super) async fn api(
    url: &str,
    token: &str,
    body: Value,
) -> std::result::Result<Value, Failure> {
    let client = client()?;
    let request = if url.ends_with("/bots.info") || url.ends_with("/users.info") {
        client.get(url).query(&body)
    } else if url == OPEN {
        client
            .post(url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body("")
    } else {
        client.post(url).json(&body)
    };
    let mut response = request
        .timeout(WAIT)
        .bearer_auth(token)
        .send()
        .await
        .map_err(retry)?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(Failure::Auth);
    }
    if !response.status().is_success() {
        return Err(Failure::Retry);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(retry)? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(Failure::Retry);
        }
        bytes.extend_from_slice(&chunk);
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(retry)?;
    if v["ok"] == true {
        return Ok(v);
    }
    match v["error"].as_str() {
        Some(
            "invalid_auth"
            | "not_authed"
            | "token_revoked"
            | "token_expired"
            | "account_inactive"
            | "missing_scope"
            | "not_allowed_token_type"
            | "app_not_found"
            | "socket_mode_disabled",
        ) => Err(Failure::Auth),
        _ => Err(Failure::Retry),
    }
}

pub(super) async fn verify(t: &Tokens) -> std::result::Result<(String, String, String), Failure> {
    let auth = api("https://slack.com/api/auth.test", &t.bot, json!({})).await?;
    let team = auth["team_id"]
        .as_str()
        .filter(|s| valid_id(s, "T"))
        .ok_or(Failure::Auth)?;
    let bot = auth["bot_id"]
        .as_str()
        .filter(|s| valid_id(s, "B"))
        .ok_or(Failure::Auth)?;
    let info = api(
        "https://slack.com/api/bots.info",
        &t.bot,
        json!({"bot":bot}),
    )
    .await?;
    let app = info["bot"]["app_id"]
        .as_str()
        .filter(|s| valid_id(s, "A"))
        .ok_or(Failure::Auth)?;
    let name = auth["team"].as_str().unwrap_or(team);
    let mut ws = open(t).await?;
    let hello = timeout(WAIT, ws.next())
        .await
        .map_err(retry)?
        .ok_or(Failure::Retry)?
        .map_err(retry)?;
    check_hello(
        &serde_json::from_str(hello.to_text().map_err(retry)?).map_err(retry)?,
        app,
    )?;
    Ok((team.into(), app.into(), name.into()))
}

pub(super) fn safe_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "wss"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
            && u.fragment().is_none()
            && u.domain()
                .is_some_and(|d| d == "slack.com" || d.ends_with(".slack.com"))
    })
}

pub(super) async fn open(
    t: &Tokens,
) -> std::result::Result<WebSocketStream<reqwest::Upgraded>, Failure> {
    let response = api(OPEN, &t.app, json!({})).await?;
    let url = response["url"]
        .as_str()
        .filter(|s| safe_url(s))
        .ok_or(Failure::Retry)?;
    upgrade(&url.replacen("wss:", "https:", 1)).await
}

pub(super) async fn upgrade(
    url: &str,
) -> std::result::Result<WebSocketStream<reqwest::Upgraded>, Failure> {
    // Tungstenite traces its raw handshake, including the ticket. Upgrade
    // over the same redirect-free rustls client used for the Web API.
    let key = generate_key();
    let reply = timeout(
        WAIT,
        client()?
            .get(url)
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", &key)
            .send(),
    )
    .await
    .map_err(retry)?
    .map_err(retry)?;
    if matches!(reply.status().as_u16(), 401 | 403) {
        return Err(Failure::Auth);
    }
    if reply.status() != 101
        || reply
            .headers()
            .get("sec-websocket-accept")
            .is_none_or(|v| v.as_bytes() != derive_accept_key(key.as_bytes()).as_bytes())
        || reply
            .headers()
            .get("upgrade")
            .is_none_or(|v| !v.as_bytes().eq_ignore_ascii_case(b"websocket"))
        || reply
            .headers()
            .get("connection")
            .is_none_or(|v| !v.as_bytes().eq_ignore_ascii_case(b"upgrade"))
    {
        return Err(Failure::Retry);
    }
    let stream = timeout(WAIT, reply.upgrade())
        .await
        .map_err(retry)?
        .map_err(retry)?;
    let config = WebSocketConfig::default()
        .max_frame_size(Some(LIMIT))
        .max_message_size(Some(LIMIT));
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

fn check_hello(v: &Value, app: &str) -> std::result::Result<(), Failure> {
    if v["type"] != "hello" {
        return Err(Failure::Retry);
    }
    if v["connection_info"]["app_id"] != app {
        return Err(Failure::Auth);
    }
    Ok(())
}

pub(super) async fn socket<S, F, Fut>(
    mut ws: WebSocketStream<S>,
    app: &str,
    heartbeat: Duration,
    pong_timeout: Duration,
    mut handle: F,
) -> std::result::Result<(), Failure>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    F: FnMut(Value) -> Fut,
    Fut: Future<Output = std::result::Result<(), Failure>>,
{
    let mut ready = false;
    let mut awaiting = false;
    let mut deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let outgoing = match tokio::time::timeout_at(deadline, ws.next()).await {
            Err(_) if !ready || awaiting => return Err(Failure::Retry),
            Err(_) => {
                awaiting = true;
                deadline = tokio::time::Instant::now() + pong_timeout;
                Message::Ping(Default::default())
            }
            Ok(None | Some(Err(_) | Ok(Message::Close(_)))) => return Err(Failure::Retry),
            Ok(Some(Ok(Message::Text(data)))) => {
                let v: Value = serde_json::from_str(&data).map_err(retry)?;
                if v["type"] == "disconnect" {
                    return Ok(());
                }
                if !ready {
                    check_hello(&v, app)?;
                    ready = true;
                }
                if !awaiting {
                    deadline = tokio::time::Instant::now() + heartbeat;
                }
                let id = v["envelope_id"].as_str().map(String::from);
                if id.is_none() && v["type"] != "hello" {
                    continue;
                }
                handle(v).await?;
                let Some(id) = id else { continue };
                Message::text(json!({"envelope_id":id}).to_string())
            }
            Ok(Some(Ok(Message::Ping(bytes)))) => {
                if ready && !awaiting {
                    deadline = tokio::time::Instant::now() + heartbeat;
                }
                Message::Pong(bytes)
            }
            Ok(Some(Ok(Message::Pong(_)))) if awaiting => {
                awaiting = false;
                deadline = tokio::time::Instant::now() + heartbeat;
                continue;
            }
            _ => continue,
        };
        timeout(WAIT, ws.send(outgoing))
            .await
            .map_err(retry)?
            .map_err(retry)?;
    }
}

pub(super) async fn display_name(url: &str, token: &str, member: &str) -> String {
    let Ok(value) = api(url, token, json!({"user":member})).await else {
        return String::new();
    };
    let profile = &value["user"]["profile"];
    ["display_name", "real_name"]
        .into_iter()
        .filter_map(|key| profile[key].as_str())
        .map(clean_name)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' |
                    '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
                )
        })
        .take(80)
        .collect::<String>()
        .trim()
        .to_owned()
}
