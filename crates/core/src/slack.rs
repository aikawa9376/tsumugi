use tsumugi_protocol::{SlackState, SlackStatus};

/// Slack takes an app name of at most 35 characters.
pub fn manifest(name: &str) -> String {
    let app: String = name.chars().take(35).collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "display_information": {"name": app.trim_end()},
        "features": {
            "bot_user": {"display_name": name},
            "app_home": {
                "messages_tab_enabled": true,
                "messages_tab_read_only_enabled": false
            }
        },
        "oauth_config": {"scopes": {"bot": ["im:history", "users:read", "chat:write"]}},
        "settings": {
            "event_subscriptions": {"bot_events": ["message.im"]},
            "socket_mode_enabled": true
        }
    }))
    .unwrap()
}

pub fn status(state: &SlackState) -> &str {
    match &state.status {
        SlackStatus::Off => "Off",
        SlackStatus::Connecting => "Connecting…",
        SlackStatus::Connected => "Connected",
        SlackStatus::Failed(reason) => reason,
    }
}

pub fn refresh(state: &SlackState) -> bool {
    state.enabled && (!matches!(state.status, SlackStatus::Failed(_)) || state.retrying)
}

pub fn person(state: &SlackState, id: &str) -> String {
    state
        .names
        .get(id)
        .map_or_else(|| id.into(), |name| format!("{name} ({id})"))
}
