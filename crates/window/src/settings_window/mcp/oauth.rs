//! Sign in on the PC, even when the server runs on a remote work machine.
use super::*;
use crate::components::SettingRow;
use crate::connector_callback;
use dioxus::core::Task;
use tsumugi_protocol::{
    McpOAuthAction as Action, McpOAuthConfig as Config, McpOAuthStatus as Status, Secret,
};

fn request(id: &str, action: Action) -> Ask {
    Ask::McpOAuth {
        id: id.into(),
        action: Box::new(action),
    }
}

impl State {
    pub(super) fn auth_status(mut self, id: String) {
        if !self.oauth {
            return;
        }
        let answer = self.ask(request(&id, Action::Status));
        spawn(async move {
            match answer.await {
                Answer::McpOAuth(status) => {
                    self.auth.write().insert(id, *status);
                }
                other => self.error.set(Some(crate::link::refusal(other))),
            }
        });
    }
    fn completed(mut self, id: String, answer: Answer) {
        match answer {
            Answer::McpOAuth(status) => {
                self.auth.write().insert(id.clone(), *status);
                self.probes.write().remove(&id);
                self.login.set(None);
                self.error.set(None);
            }
            other => self.error.set(Some(crate::link::refusal(other))),
        }
    }
    pub(super) fn auth_label(self, id: &str) -> &'static str {
        if !self.oauth {
            return "OAuth requires work protocol 71. Update the work host.";
        }
        let auth = self.auth.read();
        let Some(status) = auth.get(id) else {
            return "Not signed in";
        };
        if status.needs_login
            || status.signed_in
                && matches!(
                    self.probes.read().get(id),
                    Some(Probe::Done(Ok(McpProbeStatus::NeedsAuth { .. })))
                )
        {
            "Sign in again"
        } else if status.signed_in {
            "Signed in"
        } else {
            "Not signed in"
        }
    }
}

#[component]
pub(super) fn Controls(id: String, enabled: bool) -> Element {
    let mut state = use_context::<State>();
    let label = state.auth_label(&id);
    let configured = state
        .auth
        .read()
        .get(&id)
        .is_some_and(|s| s.signed_in || s.needs_login);
    let available = enabled && state.auth.read().contains_key(&id);
    let open = {
        let id = id.clone();
        move |_| {
            state.login.set(Some(id.clone()));
            state.error.set(None);
            scroll_to_top();
        }
    };
    let sign_out = move |_| {
        let id = id.clone();
        let answer = state.ask(request(&id, Action::SignOut));
        spawn(async move { state.completed(id, answer.await) });
    };
    rsx! {
        div { class: "settings-row",
            div { class: "settings-row-label", "OAuth · {label}" }
            if state.oauth {
                div { class: "settings-row-control",
                    Button {
                        disabled: !available,
                        onclick: open,
                        if configured { "Sign in again" } else { "Sign in" }
                    }
                    if configured {
                        Button { onclick: sign_out, "Sign out" }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Panel(id: String, initial: Status) -> Element {
    let mut state = use_context::<State>();
    let mut config = use_signal(|| initial.review.config.clone());
    let mut secret = use_signal(String::new);
    let mut pasted = use_signal(String::new);
    let mut review = use_signal(|| None::<Status>);
    let mut waiting = use_signal(|| None::<String>);
    let mut listening = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut waiter = use_signal(|| None::<Task>);
    let mut stop = move || {
        if let Some(task) = waiter.write().take() {
            task.cancel();
        }
    };
    let mut finish = {
        let id = id.clone();
        move |url: String| {
            if *busy.peek() {
                return;
            }
            busy.set(true);
            let id = id.clone();
            let answer = state.ask(request(
                &id,
                Action::Finish {
                    redirected: Secret::new(url),
                },
            ));
            spawn(async move {
                let answer = answer.await;
                busy.set(false);
                state.completed(id, answer);
            });
        }
    };
    let start = {
        let id = id.clone();
        let finish = finish.clone();
        move |_| {
            let Some(status) = review() else { return };
            busy.set(true);
            state.error.set(None);
            let client_secret = (!secret.peek().is_empty()).then(|| Secret::new(secret()));
            secret.set(String::new());
            let answer = state.ask(request(
                &id,
                Action::Start {
                    review: status.review,
                    client_secret,
                },
            ));
            let mut finish = finish.clone();
            let id = id.clone();
            let task = spawn(async move {
                let result = answer.await;
                busy.set(false);
                let Answer::McpOAuthLogin { authorize_url, .. } = result else {
                    state.error.set(Some(crate::link::refusal(result)));
                    review.set(None);
                    return;
                };
                state.auth_status(id);
                let listener = connector_callback::open(&authorize_url).await;
                waiting.set(Some(authorize_url));
                if let Some(listener) = listener {
                    listening.set(true);
                    let result = listener.redirected(connector_callback::WAIT).await;
                    listening.set(false);
                    if let Ok(url) = result {
                        finish(url);
                    }
                }
            });
            waiter.set(Some(task));
        }
    };
    let inspect = move |_| {
        busy.set(true);
        state.error.set(None);
        let answer = state.ask(request(&id, Action::Review { config: config() }));
        spawn(async move {
            let result = answer.await;
            busy.set(false);
            match result {
                Answer::McpOAuth(status) => review.set(Some(*status)),
                other => state.error.set(Some(crate::link::refusal(other))),
            }
        });
    };
    let submit = move |_| {
        stop();
        listening.set(false);
        let url = pasted();
        pasted.set(String::new());
        finish(url);
    };
    let resource = initial.review.resource.clone();
    let redirect = tsumugi_model::connector::REDIRECT_URI;
    rsx! {
        SettingGroup { title: "OAuth · {resource}",
            if let Some(url) = waiting() {
                div { class: "settings-row",
                    div { class: "settings-row-label",
                        if listening() { "Waiting for the browser on port 47293…" }
                        else { "Paste the complete redirect URL to finish." }
                    }
                    Button { onclick: move |_| crate::bridge::open_args([url.as_str()]), "Open again" }
                }
                SettingRow { label: "Redirect URL", hint: "Paste the final address here if automatic capture fails.",
                    input {
                        class: "settings-command mcp-wide",
                        r#type: "password",
                        autocomplete: "off",
                        value: "{pasted}",
                        oninput: move |e| pasted.set(e.value()),
                    }
                    Button { disabled: busy() || pasted().is_empty(), onclick: submit, "Finish" }
                }
            } else if let Some(status) = review() {
                div { class: "settings-row",
                    div { class: "settings-row-label",
                        "Confirm access to {status.review.resource}"
                        for (label, value) in fields(&status.review.config) {
                            div { class: "settings-hint mcp-target", "{label} · {value}" }
                        }
                        if status.secret_set && secret().is_empty() { "The stored client secret will be used." }
                    }
                    div { class: "settings-row-control",
                        Button { disabled: busy(), onclick: move |_| review.set(None), "Back" }
                        Button { disabled: busy(), onclick: start, "Confirm and open browser" }
                    }
                }
            } else {
                div { class: "settings-row",
                    "Leave endpoints blank for discovery and Client ID blank for automatic registration. Register {redirect} for a manual client."
                }
                for (index, (label, value)) in fields(&config()).into_iter().enumerate() {
                    SettingRow { key: "{label}", label: "{label}", hint: "",
                        input {
                            class: "settings-command mcp-wide",
                            aria_label: label,
                            value: "{value}",
                            disabled: busy(),
                            oninput: move |e| {
                                let mut c = config.write();
                                let field = match index {
                                    0 => &mut c.issuer,
                                    1 => &mut c.authorize,
                                    2 => &mut c.token,
                                    3 => &mut c.registration,
                                    4 => &mut c.client_id,
                                    _ => &mut c.scopes,
                                };
                                *field = e.value().trim_start().into();
                            },
                        }
                    }
                }
                if initial.secret_set {
                    div { class: "settings-hint", "Client secret set. Leave blank to keep it for the same client and endpoints." }
                }
                SettingRow { label: "Client Secret", hint: "Optional for a registered client.",
                    input {
                        class: "settings-command",
                        r#type: "password",
                        autocomplete: "off",
                        value: "{secret}",
                        oninput: move |e| secret.set(e.value()),
                    }
                }
                Button { disabled: busy(), onclick: inspect, "Review OAuth" }
            }
            Button {
                onclick: move |_| {
                    stop();
                    state.login.set(None);
                    state.error.set(None);
                },
                "Cancel"
            }
        }
    }
}

fn fields(c: &Config) -> [(&'static str, String); 6] {
    [
        ("Issuer", c.issuer.clone()),
        ("Authorization endpoint", c.authorize.clone()),
        ("Token endpoint", c.token.clone()),
        ("Registration endpoint", c.registration.clone()),
        ("Client ID", c.client_id.clone()),
        ("Scopes (space separated)", c.scopes.clone()),
    ]
}
