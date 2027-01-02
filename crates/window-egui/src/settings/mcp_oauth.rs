//! Signing in to a remote MCP server. The browser is opened on this
//! computer, even when the server runs on a remote work machine.
use super::{
    mcp::{self, Mcp, field, forget},
    widgets::Cx,
};
use crate::forms::parts::{self, Weight, button, note, section};
use eframe::egui::{self, Ui};
use std::sync::mpsc;
use tsumugi_protocol::{
    Answer, Ask, McpOAuthAction as Action, McpOAuthConfig as Config, McpOAuthStatus as Status,
    Secret,
};
use tsumugi_window_shared::{connector_callback, link::refusal};

pub(super) enum Told {
    Status(String, Answer),
    Reviewed(Answer),
    Started(Answer),
    /// The browser is to be opened at this address; whether the redirect is
    /// listened for.
    Open(String, bool),
    Redirected(String),
    Completed(String, Answer),
}

/// Signing in to one server.
pub struct Login {
    id: String,
    /// The endpoints and client as written, once the server has told its own.
    config: Option<Config>,
    secret: String,
    pasted: String,
    review: Option<Status>,
    url: Option<String>,
    listening: bool,
    busy: bool,
    waiter: Option<tokio::task::AbortHandle>,
}

impl Login {
    pub fn new(id: String) -> Self {
        Self {
            id,
            config: None,
            secret: String::new(),
            pasted: String::new(),
            review: None,
            url: None,
            listening: false,
            busy: false,
            waiter: None,
        }
    }

    /// Stops waiting for the browser.
    fn stop(&mut self) {
        if let Some(waiter) = self.waiter.take() {
            waiter.abort();
        }
        self.listening = false;
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        self.stop();
    }
}

fn secret_id() -> egui::Id {
    egui::Id::unique("mcp oauth secret")
}

fn pasted_id() -> egui::Id {
    egui::Id::unique("mcp oauth redirect")
}

fn request(id: &str, action: Action) -> Ask {
    Ask::McpOAuth {
        id: id.into(),
        action: Box::new(action),
    }
}

fn send(
    cx: &Cx<'_, '_>,
    answers: &mpsc::Sender<mcp::Told>,
    ask: Ask,
    told: impl FnOnce(Answer) -> Told + Send + 'static,
) {
    mcp::ask(cx, answers, ask, |answer| mcp::Told::OAuth(told(answer)));
}

pub(super) fn ask_status(cx: &Cx<'_, '_>, answers: &mpsc::Sender<mcp::Told>, id: &str) {
    let of = id.to_owned();
    send(cx, answers, request(id, Action::Status), |answer| {
        Told::Status(of, answer)
    });
}

/// How signing in stands, as a row says it.
pub(super) fn label(
    supported: bool,
    status: Option<&Status>,
    refused: impl FnOnce() -> bool,
) -> &'static str {
    if !supported {
        return "OAuth requires work protocol 71. Update the work host.";
    }
    let Some(status) = status else {
        return "Not signed in";
    };
    if status.needs_login || status.signed_in && refused() {
        "Sign in again"
    } else if status.signed_in {
        "Signed in"
    } else {
        "Not signed in"
    }
}

pub(super) fn receive(page: &mut Mcp, ui: &Ui, cx: &Cx<'_, '_>, told: Told) {
    match told {
        Told::Status(id, Answer::McpOAuth(status)) => {
            page.auth.insert(id, *status);
        }
        Told::Status(_, other) => page.error = Some(refusal(other)),
        Told::Completed(id, Answer::McpOAuth(status)) => {
            page.signed(&id);
            page.auth.insert(id, *status);
            page.login = None;
            page.error = None;
        }
        Told::Completed(_, other) => {
            page.error = Some(refusal(other));
            if let Some(login) = &mut page.login {
                login.busy = false;
            }
        }
        Told::Reviewed(answer) => {
            let Some(login) = &mut page.login else {
                return;
            };
            login.busy = false;
            match answer {
                Answer::McpOAuth(status) => login.review = Some(*status),
                other => page.error = Some(refusal(other)),
            }
        }
        Told::Started(answer) => {
            let Some(login) = &mut page.login else {
                return;
            };
            login.busy = false;
            let Answer::McpOAuthLogin { authorize_url, .. } = answer else {
                page.error = Some(refusal(answer));
                login.review = None;
                return;
            };
            ask_status(cx, &page.answers.0, &login.id);
            let Some(runtime) = &cx.draw.state.runtime else {
                return;
            };
            let (answers, ctx) = (page.answers.0.clone(), ui.ctx().clone());
            let waiter = runtime.spawn(async move {
                let tell = |told| {
                    let _ = answers.send(mcp::Told::OAuth(told));
                    ctx.request_repaint();
                };
                // Bound before the browser opens, so a fast redirect cannot
                // outrun it.
                let listener = connector_callback::bind(&authorize_url).await;
                tell(Told::Open(authorize_url, listener.is_some()));
                if let Some(listener) = listener
                    && let Ok(url) = listener.redirected(connector_callback::WAIT).await
                {
                    tell(Told::Redirected(url));
                }
            });
            login.waiter = Some(waiter.abort_handle());
        }
        Told::Open(url, listening) => {
            if let Some(login) = &mut page.login {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                (login.url, login.listening) = (Some(url), listening);
            }
        }
        Told::Redirected(url) => finish(page, cx, url),
    }
}

fn finish(page: &mut Mcp, cx: &Cx<'_, '_>, url: String) {
    let Some(login) = &mut page.login else {
        return;
    };
    login.listening = false;
    if std::mem::replace(&mut login.busy, true) {
        return;
    }
    let redirected = Secret::new(url);
    let action = Action::Finish { redirected };
    let of = login.id.clone();
    send(cx, &page.answers.0, request(&login.id, action), |answer| {
        Told::Completed(of, answer)
    });
}

/// A server's row of signing in and out.
pub(super) fn controls(page: &mut Mcp, ui: &mut Ui, cx: &Cx<'_, '_>, id: &str, on: bool) {
    let theme = cx.theme();
    let status = page.auth.get(id);
    let configured = status.is_some_and(|s| s.signed_in || s.needs_login);
    let available = on && status.is_some();
    let supported = page.can_oauth();
    let says = label(supported, status, || page.needs_auth(id));
    let (mut open, mut out) = (false, false);
    parts::row(ui, theme, &format!("OAuth · {says}"), "", |ui| {
        if !supported {
            return;
        }
        if configured {
            out = button(ui, theme, Weight::Plain, "Sign out", true);
        }
        let label = if configured {
            "Sign in again"
        } else {
            "Sign in"
        };
        open = button(ui, theme, Weight::Plain, label, available);
    });
    if open {
        forget(ui.ctx(), &mut vec![secret_id(), pasted_id()]);
        page.login = Some(Login::new(id.to_owned()));
        page.error = None;
    }
    if out {
        let of = id.to_owned();
        send(
            cx,
            &page.answers.0,
            request(id, Action::SignOut),
            |answer| Told::Completed(of, answer),
        );
    }
}

fn fields(c: &mut Config) -> [(&'static str, &mut String); 6] {
    [
        ("Issuer", &mut c.issuer),
        ("Authorization endpoint", &mut c.authorize),
        ("Token endpoint", &mut c.token),
        ("Registration endpoint", &mut c.registration),
        ("Client ID", &mut c.client_id),
        ("Scopes (space separated)", &mut c.scopes),
    ]
}

/// The panel of the server being signed in to.
pub(super) fn show(page: &mut Mcp, ui: &mut Ui, cx: &Cx<'_, '_>) {
    let theme = cx.theme();
    let Some(login) = &mut page.login else {
        return;
    };
    let Some(initial) = page.auth.get(&login.id) else {
        return;
    };
    let config = login
        .config
        .get_or_insert_with(|| initial.review.config.clone());
    section(ui, theme, &format!("OAuth · {}", initial.review.resource));
    let mut submit = false;
    let mut start = false;
    let mut inspect = false;
    let busy = login.busy;
    if let Some(url) = &login.url {
        let says = if login.listening {
            "Waiting for the browser on port 47293…"
        } else {
            "Paste the complete redirect URL to finish."
        };
        parts::row(ui, theme, says, "", |ui| {
            if button(ui, theme, Weight::Plain, "Open again", true) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        });
        parts::row(
            ui,
            theme,
            "Redirect URL",
            "Paste the final address here if automatic capture fails.",
            |ui| {
                let ready = !busy && !login.pasted.is_empty();
                submit = button(ui, theme, Weight::Plain, "Finish", ready);
                let pasted = &mut login.pasted;
                field(
                    ui,
                    theme,
                    pasted_id(),
                    "Redirect URL",
                    "",
                    320.,
                    pasted,
                    true,
                );
            },
        );
    } else if let Some(status) = &login.review {
        let mut back = false;
        parts::card_item(ui, theme, |ui| {
            note(
                ui,
                theme,
                &format!("Confirm access to {}", status.review.resource),
            );
            let mut shown = status.review.config.clone();
            for (label, value) in fields(&mut shown) {
                note(ui, theme, &format!("{label} · {value}"));
            }
            if status.secret_set && login.secret.is_empty() {
                note(ui, theme, "The stored client secret will be used.");
            }
            ui.horizontal(|ui| {
                start = button(
                    ui,
                    theme,
                    Weight::Primary,
                    "Confirm and open browser",
                    !busy,
                );
                back = button(ui, theme, Weight::Plain, "Back", !busy);
            });
        });
        if back {
            login.review = None;
        }
    } else {
        let redirect = tsumugi_model::connector::REDIRECT_URI;
        parts::card_note(
            ui,
            theme,
            &format!(
                "Leave endpoints blank for discovery and Client ID blank for automatic registration. Register {redirect} for a manual client."
            ),
        );
        for (label, value) in fields(config) {
            parts::row(ui, theme, label, "", |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    let id = egui::Id::unique(("mcp oauth", label));
                    if field(ui, theme, id, label, "", 320., value, false).changed() {
                        *value = value.trim_start().to_owned();
                    }
                });
            });
        }
        if initial.secret_set {
            parts::card_note(
                ui,
                theme,
                "Client secret set. Leave blank to keep it for the same client and endpoints.",
            );
        }
        parts::row(
            ui,
            theme,
            "Client Secret",
            "Optional for a registered client.",
            |ui| {
                let secret = &mut login.secret;
                field(
                    ui,
                    theme,
                    secret_id(),
                    "Client Secret",
                    "",
                    320.,
                    secret,
                    true,
                );
            },
        );
        parts::card_item_compact(ui, theme, |ui| {
            inspect = button(ui, theme, Weight::Plain, "Review OAuth", !busy);
        });
    }
    let cancel = parts::card_item_compact(ui, theme, |ui| {
        button(ui, theme, Weight::Plain, "Cancel", true)
    })
    .inner;
    if inspect {
        login.busy = true;
        page.error = None;
        let action = Action::Review {
            config: config.clone(),
        };
        send(
            cx,
            &page.answers.0,
            request(&login.id, action),
            Told::Reviewed,
        );
    } else if start && let Some(status) = &login.review {
        login.busy = true;
        page.error = None;
        let secret = std::mem::take(&mut login.secret);
        forget(ui.ctx(), &mut vec![secret_id()]);
        let action = Action::Start {
            review: status.review.clone(),
            client_secret: (!secret.is_empty()).then(|| Secret::new(secret)),
        };
        send(
            cx,
            &page.answers.0,
            request(&login.id, action),
            Told::Started,
        );
    } else if submit {
        login.stop();
        let url = std::mem::take(&mut login.pasted);
        forget(ui.ctx(), &mut vec![pasted_id()]);
        finish(page, cx, url);
    }
    if cancel {
        forget(ui.ctx(), &mut vec![secret_id(), pasted_id()]);
        page.login = None;
        page.error = None;
    }
}
