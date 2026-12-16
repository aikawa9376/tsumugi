//! Signing a bot in to a connector from its row in the bot sheet: the guide,
//! the client, the browser and the address it is redirected to, all in the
//! window.
use dioxus::core::Task;
use dioxus::prelude::*;
use tsumugi_core::host::Link;
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask, BOT_CONNECTOR_LOGIN, BotConnector, Secret};

use crate::bridge::AppCtx;
use crate::components::Button;
use crate::connector_callback::{self, Ended};

/// Whether the work host takes the sign-in asks: it speaks protocol 59. One
/// that does not is signed in to with the script in a terminal.
pub(super) fn speaks(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_CONNECTOR_LOGIN)
}

/// The client to send before the login, if any: none when the one kept is
/// used, else the id and secret typed, which must both be there.
fn client_to_send(
    kept: bool,
    replace: bool,
    id: &str,
    secret: &str,
) -> Result<Option<(String, Secret)>, &'static str> {
    if kept && !replace {
        return Ok(None);
    }
    let id = id.trim();
    let secret = secret.trim();
    if id.is_empty() || secret.is_empty() {
        return Err("Enter both the Client ID and the Client Secret");
    }
    Ok(Some((id.to_owned(), Secret::new(secret))))
}

/// What the user must do at the service for the connector `id`, besides
/// registering the redirect address.
fn hint(id: &str) -> &'static str {
    match id {
        "google" => {
            "Allow the client to \"Use this client for an AI-powered agent\", and enable the MCP \
             and the product APIs in its Cloud project; otherwise its servers answer \
             401 invalid_token."
        }
        "slack" => "Register http://localhost as a redirect in the app's manifest.",
        _ => "",
    }
}

/// How far the panel is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// The guide and the client, before the browser.
    Guide,
    /// The work host is asked, before the browser opens.
    Starting,
    /// The browser was sent to `url`; `listening` when the redirect is caught
    /// here, else it is pasted.
    Waiting { url: String, listening: bool },
    /// The work host exchanges the code.
    Finishing,
}

/// Where the panel goes back to when finishing failed: for a pasted address,
/// the wait, which the paste ended the listening of; else the start.
fn after_failure(before: Step, from_paste: bool) -> Step {
    match before {
        Step::Waiting { url, .. } if from_paste => Step::Waiting {
            url,
            listening: false,
        },
        _ => Step::Guide,
    }
}

/// The ask that begins the login of `connector`, after the client typed is
/// kept when there is one. The secret goes no further than this ask.
async fn begin(
    app: AppCtx,
    environment: &EnvironmentId,
    (project, bot, connector): (&str, &str, &str),
    client: Option<(String, Secret)>,
) -> Result<String, String> {
    let said = |answer| match answer {
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        _ => Err("The work host did not confirm it".to_owned()),
    };
    if let Some((client_id, client_secret)) = client {
        // Plain asks: a mutation would be journaled, with the secret in it.
        match app
            .ask_in(
                environment,
                Ask::SetBotConnectorClient {
                    project: project.to_owned(),
                    bot: bot.to_owned(),
                    connector: connector.to_owned(),
                    client_id,
                    client_secret,
                },
            )
            .await
        {
            Answer::Done => {}
            other => return said(other),
        }
    }
    match app
        .ask_in(
            environment,
            Ask::StartBotConnectorLogin {
                project: project.to_owned(),
                bot: bot.to_owned(),
                connector: connector.to_owned(),
            },
        )
        .await
    {
        Answer::BotConnectorLogin { authorize_url, .. } => Ok(authorize_url),
        other => said(other),
    }
}

#[component]
pub(super) fn SignInPanel(
    environment: EnvironmentId,
    project: String,
    bot: String,
    row: BotConnector,
    onsigned: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_context::<AppCtx>();
    let found = tsumugi_model::connector::find(&row.id);
    let label = found.map_or(row.label.as_str(), |f| f.label);
    let mut replace = use_signal(|| false);
    let mut client_id = use_signal(String::new);
    let mut client_secret = use_signal(String::new);
    let mut pasted = use_signal(String::new);
    let mut step = use_signal(|| Step::Guide);
    let mut error = use_signal(|| None::<String>);
    // The listener's wait, ended with the panel: its listener is dropped then.
    let mut waiter = use_signal(|| None::<Task>);
    let kept = row.client;
    let connector = row.id.clone();

    let mut stop = move || {
        if let Some(task) = waiter.write().take() {
            task.cancel();
        }
    };
    let cancel = move |_| {
        stop();
        client_id.set(String::new());
        client_secret.set(String::new());
        onclose.call(());
    };

    // The work host takes `redirected` and the row becomes signed in.
    let finish = {
        let (environment, project, bot, connector) = (
            environment.clone(),
            project.clone(),
            bot.clone(),
            connector.clone(),
        );
        move |redirected: String, from_paste: bool| {
            let (environment, project, bot, connector) = (
                environment.clone(),
                project.clone(),
                bot.clone(),
                connector.clone(),
            );
            let before = step();
            step.set(Step::Finishing);
            error.set(None);
            spawn(async move {
                let answer = app
                    .ask_in(
                        &environment,
                        Ask::FinishBotConnectorLogin {
                            project,
                            bot,
                            connector,
                            redirected,
                        },
                    )
                    .await;
                match answer {
                    Answer::Done => {
                        app.notice("Signed in".into());
                        onsigned.call(());
                        onclose.call(());
                    }
                    Answer::Failed { text } | Answer::Unconfirmed { text } => {
                        error.set(Some(text));
                        // A wrong address pasted leaves the login waiting for
                        // the right one; a redirect that failed ends it.
                        step.set(after_failure(before, from_paste));
                    }
                    _ => {
                        error.set(Some("The work host did not confirm it".into()));
                        step.set(after_failure(before, from_paste));
                    }
                }
            });
        }
    };

    let start = {
        let (environment, project, bot, connector) = (
            environment.clone(),
            project.clone(),
            bot.clone(),
            connector.clone(),
        );
        let finish = finish.clone();
        move |_| {
            if step() != Step::Guide {
                return;
            }
            let client = match client_to_send(kept, replace(), &client_id(), &client_secret()) {
                Ok(client) => client,
                Err(text) => {
                    error.set(Some(text.into()));
                    return;
                }
            };
            // Out of the fields as it goes on: nothing keeps it here.
            client_id.set(String::new());
            client_secret.set(String::new());
            error.set(None);
            step.set(Step::Starting);
            let (environment, project, bot, connector) = (
                environment.clone(),
                project.clone(),
                bot.clone(),
                connector.clone(),
            );
            let mut finish = finish.clone();
            let task = spawn(async move {
                let url = match begin(app, &environment, (&project, &bot, &connector), client).await
                {
                    Ok(url) => url,
                    Err(text) => {
                        error.set(Some(text));
                        step.set(Step::Guide);
                        return;
                    }
                };
                crate::bridge::open_args([url.as_str()]);
                let listener = match connector_callback::state_of(&url) {
                    Some(state) => connector_callback::listen(connector_callback::PORT, state)
                        .await
                        .ok(),
                    None => None,
                };
                let Some(listener) = listener else {
                    // Busy, or no state to look for: the address is pasted.
                    step.set(Step::Waiting {
                        url,
                        listening: false,
                    });
                    return;
                };
                step.set(Step::Waiting {
                    url,
                    listening: true,
                });
                match listener.redirected(connector_callback::WAIT).await {
                    Ok(redirected) => finish(redirected, false),
                    Err(Ended::TimedOut) => {
                        error.set(Some(
                            "No redirect came within ten minutes. Sign in again to retry.".into(),
                        ));
                        step.set(Step::Guide);
                    }
                    Err(Ended::Stopped) => {
                        error.set(Some("The sign-in stopped listening.".into()));
                        step.set(Step::Guide);
                    }
                }
            });
            waiter.set(Some(task));
        }
    };

    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if crate::keys::of_field(&event).is_some_and(|key| key.key == "Escape") {
            stop();
            client_id.set(String::new());
            client_secret.set(String::new());
            onclose.call(());
        }
    };
    let copy = move |text: String| {
        move |_| match crate::clipboard::copy_to_clipboard(&text) {
            Ok(()) => app.notice("Copied".into()),
            Err(e) => app.notice(format!("cannot copy: {e}")),
        }
    };
    let current = step();
    let editing = current == Step::Guide;
    let redirect = tsumugi_model::connector::REDIRECT_URI;
    let registration = found.map(|f| f.registration);
    let hint = hint(&row.id);
    let ask_client = !kept || replace();
    rsx! {
        div { class: "connector-login",
            if editing {
                p { class: "adding-note",
                    "Register an OAuth client of your own with {label}, and give it this redirect address:"
                }
                div { class: "connector-login-line",
                    code { "{redirect}" }
                    Button { onclick: copy(redirect.to_owned()), "Copy" }
                    if let Some(page) = registration {
                        Button { onclick: move |_| crate::bridge::open_args([page]), "Open registration page" }
                    }
                }
                if !hint.is_empty() {
                    p { class: "adding-note", "{hint}" }
                }
                if kept {
                    div { class: "connector-login-choice",
                        label {
                            input { r#type: "radio", name: "client-{row.id}", checked: !replace(),
                                onchange: move |_| replace.set(false) }
                            " Use the kept client"
                        }
                        label {
                            input { r#type: "radio", name: "client-{row.id}", checked: replace(),
                                onchange: move |_| replace.set(true) }
                            " Replace the client"
                        }
                    }
                }
                if ask_client {
                    label { r#for: "connector-client-id", "Client ID" }
                    input { id: "connector-client-id", class: "adding-input", value: "{client_id}",
                        autocomplete: "off", spellcheck: false, onkeydown: field_key,
                        oninput: move |e| client_id.set(e.value()) }
                    label { r#for: "connector-client-secret", "Client Secret" }
                    input { id: "connector-client-secret", class: "adding-input", r#type: "password",
                        value: "{client_secret}", autocomplete: "off", spellcheck: false,
                        onkeydown: field_key, oninput: move |e| client_secret.set(e.value()) }
                    p { class: "adding-note", "The secret goes to the work host and nowhere else." }
                }
                div { class: "local-issue-actions",
                    Button { kind: "primary", onclick: start, "Sign in with browser" }
                    Button { onclick: cancel, "Cancel" }
                }
            }
            if current == Step::Starting {
                p { class: "adding-note", role: "status", "Starting the sign-in…" }
                div { class: "local-issue-actions", Button { onclick: cancel, "Cancel" } }
            }
            if let Step::Waiting { url, listening } = current.clone() {
                p { class: "adding-note", role: "status",
                    if listening {
                        "Waiting for the browser. Agree to the sign-in there; this window catches the redirect."
                    } else {
                        "This window is not listening for the redirect (port 47293 may be busy). Agree to the sign-in in the browser, then paste the address it ends on below."
                    }
                }
                div { class: "connector-login-line",
                    Button { onclick: copy(url.clone()), "Copy URL" }
                    Button { onclick: { let url = url.clone(); move |_| crate::bridge::open_args([url.as_str()]) }, "Open again" }
                }
                label { r#for: "connector-pasted", "Or paste the address the browser ended on" }
                input { id: "connector-pasted", class: "adding-input", value: "{pasted}",
                    autocomplete: "off", spellcheck: false, placeholder: "{redirect}?code=…&state=…",
                    onkeydown: field_key, oninput: move |e| pasted.set(e.value()) }
                div { class: "local-issue-actions",
                    Button { kind: "primary", disabled: pasted().trim().is_empty(),
                        onclick: {
                            let mut finish = finish.clone();
                            move |_| {
                                stop();
                                let address = std::mem::take(&mut *pasted.write());
                                finish(address.trim().to_owned(), true);
                            }
                        },
                        "Finish with this address"
                    }
                    Button { onclick: cancel, "Cancel" }
                }
            }
            if current == Step::Finishing {
                p { class: "adding-note", role: "status", "Finishing the sign-in…" }
            }
            if let Some(text) = error() {
                p { class: "adding-error", role: "alert", "{text}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::Version;

    #[test]
    fn a_work_host_that_does_not_speak_the_sign_in_is_signed_in_to_with_the_terminal_script() {
        let ready = |version| Link::Ready { version };
        assert!(speaks(Some(&ready(BOT_CONNECTOR_LOGIN))));
        assert!(!speaks(Some(&ready(Version(BOT_CONNECTOR_LOGIN.0 - 1)))));
        assert!(!speaks(Some(&Link::Refused { versions: vec![] })));
        assert!(!speaks(None));
    }

    #[test]
    fn a_kept_client_is_reused_unless_the_user_replaces_it() {
        assert_eq!(client_to_send(true, false, "", ""), Ok(None));
        assert_eq!(
            client_to_send(true, true, " id ", " secret "),
            Ok(Some(("id".into(), Secret::new("secret"))))
        );
        assert!(client_to_send(true, true, "id", "").is_err());
        assert!(client_to_send(false, false, "", "s").is_err());
        assert!(client_to_send(false, false, "id", "s").unwrap().is_some());
    }

    #[test]
    fn a_pasted_address_that_fails_leaves_the_wait_for_another_paste_and_a_redirect_that_fails_ends_it()
     {
        let waiting = Step::Waiting {
            url: "u".into(),
            listening: true,
        };
        assert_eq!(
            after_failure(waiting.clone(), true),
            Step::Waiting {
                url: "u".into(),
                listening: false
            }
        );
        assert_eq!(after_failure(waiting, false), Step::Guide);
    }

    #[test]
    fn the_guide_hints_at_what_the_service_needs() {
        assert!(hint("google").contains("AI-powered agent"));
        assert!(hint("slack").contains("http://localhost"));
        assert_eq!(hint("other"), "");
    }
}
