use super::*;
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{BOT_SLACK, Secret, SlackChange, SlackState, SlackStatus};

pub(super) fn speaks(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_SLACK)
}

/// Slack takes an app name of at most 35 characters.
fn manifest(name: &str) -> String {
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

fn status(state: &SlackState) -> &str {
    match &state.status {
        SlackStatus::Off => "Off",
        SlackStatus::Connecting => "Connecting…",
        SlackStatus::Connected => "Connected",
        SlackStatus::Failed(reason) => reason,
    }
}

fn refresh(state: &SlackState) -> bool {
    state.enabled && (!matches!(state.status, SlackStatus::Failed(_)) || state.retrying)
}

fn person(state: &SlackState, id: &str) -> String {
    state
        .names
        .get(id)
        .map_or_else(|| id.into(), |name| format!("{name} ({id})"))
}

#[component]
pub(super) fn SlackMessages(
    environment: EnvironmentId,
    project: String,
    bot: String,
    name: String,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut current = use_signal(|| None::<SlackState>);
    let mut busy = use_signal(|| false);
    let mut confirm = use_signal(|| false);
    let mut error = use_signal(String::new);
    let mut read_error = use_signal(String::new);
    let mut poll = use_future({
        let read = Ask::ReadBotSlack {
            project: project.clone(),
            bot: bot.clone(),
        };
        let environment = environment.clone();
        move || {
            let read = read.clone();
            let environment = environment.clone();
            async move {
                loop {
                    if current.peek().as_ref().is_some_and(|state| !refresh(state)) {
                        return;
                    }
                    if current.peek().is_some() {
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                    match app.ask_in(&environment, read.clone()).await {
                        Answer::BotSlack { state } => {
                            read_error.set(String::new());
                            current.set(Some(state));
                        }
                        other => {
                            read_error.set(crate::link::refusal(other));
                            if current.peek().is_none() {
                                return;
                            }
                        }
                    }
                }
            }
        }
    });
    let change = use_callback(move |change: SlackChange| {
        if busy() {
            return;
        }
        poll.cancel();
        busy.set(true);
        error.set(String::new());
        confirm.set(false);
        let allowed = matches!(change, SlackChange::Allow(_));
        let answer = app.ask_in(
            &environment,
            Ask::ChangeBotSlack {
                project: project.clone(),
                bot: bot.clone(),
                change,
            },
        );
        spawn(async move {
            match answer.await {
                Answer::BotSlack { state } => {
                    current.set(Some(state));
                    read_error.set(String::new());
                    if allowed {
                        app.notice("Ask the sender to send the message again. The first message was not kept.".into());
                    }
                }
                other => error.set(crate::link::refusal(other)),
            }
            busy.set(false);
            poll.restart();
        });
    });
    let action = move |what: SlackChange| move |_| change.call(what.clone());
    rsx! {
        section { class: "sheet-part",
            h3 { class: "sheet-heading", "Slack messages" }
            if let Some(state) = current() {
                if let Some(workspace) = state.workspace.as_ref() {
                    div { class: "connector-row",
                        label { class: "form-check",
                            input { r#type: "checkbox", checked: state.enabled, disabled: busy(),
                                onchange: move |_| change.call(SlackChange::Enabled(!state.enabled)) }
                            "Receive messages from {workspace}"
                        }
                        span { class: if matches!(state.status, SlackStatus::Failed(_)) { "adding-error" } else { "connector-state" }, "{status(&state)}" }
                    }
                    if !state.pending.is_empty() {
                        p { class: "adding-note", "Waiting for approval" }
                        for sender in &state.pending {
                            div { class: "connector-row", key: "pending-{sender.member}",
                                span { class: "form-check", style: "overflow-wrap: anywhere", "{person(&state, &sender.member)}" }
                                span { class: "connector-state", "{ago(now_ms().saturating_sub(sender.received_ms as u64))}" }
                                Button { kind: "compact", disabled: busy(), onclick: action(SlackChange::Allow(sender.member.clone())), "Allow" }
                                Button { kind: "compact", disabled: busy(), onclick: action(SlackChange::Ignore(sender.member.clone())), "Ignore" }
                            }
                        }
                    }
                    if !state.allowed.is_empty() {
                        p { class: "adding-note", "Allowed to message this bot" }
                        for member in &state.allowed {
                            div { class: "connector-row", key: "allowed-{member}",
                                span { class: "form-check", style: "overflow-wrap: anywhere", "{person(&state, member)}" }
                                Button { kind: "compact", disabled: busy(), onclick: action(SlackChange::Revoke(member.clone())), "Remove" }
                            }
                        }
                    } else if state.pending.is_empty() {
                        p { class: "adding-note", "Send the app a direct message to request access. Requests appear here." }
                    }
                    label { class: "form-check",
                        input { r#type: "checkbox", checked: state.automatic_replies, disabled: busy(),
                            onchange: move |_| change.call(SlackChange::AutoReply(!state.automatic_replies)) }
                        "Reply in Slack automatically"
                    }
                    p { class: "adding-note",
                        if state.automatic_replies { "Only the answer the bot marks for Slack is posted to the original thread." }
                        else { "Answers stay in Tsumugi." }
                    }
                    if confirm() {
                        p { class: "adding-note", "Disconnect from {workspace}? This removes both tokens and all sender permissions." }
                        div { class: "form-actions",
                            Button { onclick: move |_| confirm.set(false), "Cancel" }
                            Button { kind: "danger", disabled: busy(), onclick: action(SlackChange::Remove), "Confirm disconnect" }
                        }
                    } else {
                        div { class: "form-actions", Button { disabled: busy(), onclick: move |_| confirm.set(true), "Disconnect" }}
                    }
                } else {
                    Setup { name, busy: busy(), change }
                }
            } else if read_error().is_empty() { p { class: "adding-note", "Loading…" }}
            if !read_error().is_empty() {
                p { class: "adding-error", "{read_error}" }
                if current().is_none() { div { class: "form-actions", Button { onclick: move |_| poll.restart(), "Retry" }}}
            }
            if !error().is_empty() { p { class: "adding-error", "{error}" }}
        }
    }
}

#[component]
fn Setup(name: String, busy: bool, change: Callback<SlackChange>) -> Element {
    let app = use_context::<AppCtx>();
    // Scoped to setup so both secrets disappear on connection or closing the sheet.
    let mut app_token = use_signal(|| Secret::new(""));
    let mut bot_token = use_signal(|| Secret::new(""));
    let field_key = move |event: Event<KeyboardData>| {
        if event.key() != Key::Escape {
            event.stop_propagation();
        }
    };
    rsx! {
        p { class: "adding-note", "Let approved people talk to this bot by direct message in Slack. Each bot needs its own Slack app." }
        div { class: "connector-login",
            p { class: "adding-note", "Create an app from a manifest in Slack. Paste the copied manifest and install the app to your workspace." }
            div { class: "form-actions",
                Button { onclick: move |_| match crate::clipboard::copy_to_clipboard(&manifest(&name)) {
                        Ok(()) => app.notice("Manifest copied".into()),
                        Err(e) => app.notice(format!("Cannot copy manifest: {e}")),
                    }, "Copy manifest" }
                Button { onclick: move |_| crate::bridge::open_args(["https://api.slack.com/apps"]), "Open Slack apps" }
            }
            p { class: "adding-note", "In Basic Information, generate an app-level token with connections:write. Find the bot token under OAuth & Permissions." }
            label { r#for: "slack-app-token", "App-level token (xapp-)" }
            input { id: "slack-app-token", class: "form-field", r#type: "password", autocomplete: "off", spellcheck: false, disabled: busy,
                onkeydown: field_key, oninput: move |e| app_token.set(Secret::new(e.value().trim())) }
            label { r#for: "slack-bot-token", "Bot token (xoxb-)" }
            input { id: "slack-bot-token", class: "form-field", r#type: "password", autocomplete: "off", spellcheck: false, disabled: busy,
                onkeydown: field_key, oninput: move |e| bot_token.set(Secret::new(e.value().trim())) }
            div { class: "form-actions",
                Button { kind: "primary",
                    disabled: busy || app_token().expose().is_empty() || bot_token().expose().is_empty(),
                    onclick: move |_| change.call(SlackChange::Connect { app_token: app_token(), bot_token: bot_token() }),
                    if busy { "Connecting…" } else { "Connect" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slack_needs_a_ready_host_and_refreshes_through_recovery() {
        assert!(!speaks(None));
        assert!(!speaks(Some(&Link::Ready {
            version: tsumugi_protocol::ORDERED_FALLBACKS
        })));
        assert!(speaks(Some(&Link::Ready { version: BOT_SLACK })));
        let mut state = SlackState::default();
        assert!(!refresh(&state));
        state.enabled = true;
        state.status = SlackStatus::Failed("Offline".into());
        assert!(!refresh(&state));
        state.retrying = true;
        assert!(refresh(&state));
        assert!(status(&state).contains("Offline"));
        state.status = SlackStatus::Connected;
        assert_eq!(status(&state), "Connected");
        assert!(refresh(&state));
    }
    #[test]
    fn a_sender_is_always_identified_by_id() {
        let mut state = SlackState::default();
        assert_eq!(person(&state, "U1"), "U1");
        state.names.insert("U1".into(), "Ada".into());
        assert_eq!(person(&state, "U1"), "Ada (U1)");
    }

    #[test]
    fn manifest_accepts_messages_and_can_read_sender_names() {
        let m: serde_json::Value = serde_json::from_str(&manifest("A \"bot\"")).unwrap();
        assert_eq!(m["display_information"]["name"], "A \"bot\"");
        let long: serde_json::Value = serde_json::from_str(&manifest(&"担".repeat(40))).unwrap();
        assert_eq!(long["display_information"]["name"], "担".repeat(35));
        assert_eq!(m["features"]["app_home"]["messages_tab_enabled"], true);
        assert_eq!(
            m["features"]["app_home"]["messages_tab_read_only_enabled"],
            false
        );
        assert_eq!(m["settings"]["socket_mode_enabled"], true);
        assert_eq!(
            m["settings"]["event_subscriptions"]["bot_events"],
            serde_json::json!(["message.im"])
        );
        assert_eq!(
            m["oauth_config"]["scopes"]["bot"],
            serde_json::json!(["im:history", "users:read", "chat:write"])
        );
    }
}
