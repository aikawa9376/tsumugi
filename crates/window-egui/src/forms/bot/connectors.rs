//! The services a bot's sessions are given tools of, and signing it in to
//! them from its sheet.
use super::Cx;
use crate::{
    forms::{
        parts::{self, Pending, Weight},
        read::Read,
    },
    sidebar::Draw,
};
use eframe::egui::{self, OpenUrl, RichText, Ui};
use std::sync::mpsc;
use tsumugi_core::msg::Msg;
use tsumugi_protocol::{Answer, Ask, BOT_CONNECTOR_LOGIN, BotConnector, Secret};
use tsumugi_window_shared::{
    bot_sheet::{Step, after_failure, client_to_send, hint, sign_in_label},
    connector_callback,
    link::failure,
};

#[derive(Default)]
pub struct Connectors {
    listed: Read<Vec<BotConnector>>,
    signing: Option<SignIn>,
    signing_out: Pending,
}

impl Connectors {
    pub fn reload(&mut self) {
        self.listed.reload();
    }

    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        if self.signing_out.done() {
            self.listed.reload();
        }
        let (project, bot) = (cx.project.to_owned(), cx.bot.id.clone());
        self.listed.poll(
            ui.ctx(),
            state,
            cx.env,
            || Ask::ReadBotConnectors { project, bot },
            |answer| match answer {
                Answer::BotConnectors { connectors } => Some(connectors),
                _ => None,
            },
        );
        parts::section(ui, theme, "Connectors");
        parts::note(
            ui,
            theme,
            "Connectors give this bot's Claude Code, Codex and OpenCode sessions tools in other \
             services. Each needs its own sign-in.",
        );
        let in_window = state
            .view
            .hosts
            .get(cx.env)
            .is_some_and(|host| super::at_least(&host.link, BOT_CONNECTOR_LOGIN));
        let listed = self.listed.value.clone().unwrap_or_default();
        for found in tsumugi_model::connector::CATALOG.iter() {
            let row = listed.iter().find(|row| row.id == found.id);
            ui.horizontal_wrapped(|ui| {
                let mut on = cx.bot.connectors.iter().any(|c| c == found.id);
                let check = ui
                    .add_enabled_ui(!cx.busy, |ui| parts::check(ui, &mut on, found.label))
                    .inner;
                if check.on_hover_text(found.summary).changed() {
                    cx.send(Ask::SetBotConnector {
                        id: cx.bot.id.clone(),
                        connector: found.id.to_owned(),
                        on,
                    });
                }
                let Some(row) = row else {
                    return;
                };
                let (word, tone) = tsumugi_core::tone::connector(row.client, row.signed_in);
                ui.label(RichText::new(word).size(12.).color(theme.tone(tone)));
                if parts::button(ui, theme, Weight::Plain, sign_in_label(row), !cx.busy) {
                    self.signing = Some(SignIn::new(row.clone()));
                }
                if in_window
                    && row.signed_in
                    && parts::button(ui, theme, Weight::Plain, "Sign out", !cx.busy)
                {
                    let ask = Ask::SignOutBotConnector {
                        project: cx.project.to_owned(),
                        bot: cx.bot.id.clone(),
                        connector: row.id.clone(),
                    };
                    self.signing_out.send(state, cx.env, ask);
                }
            });
            if let Some(signing) = &mut self.signing
                && signing.row.id == found.id
            {
                let kept = egui::Frame::NONE
                    .fill(theme.var("--panel"))
                    .stroke((1., theme.var("--line-strong")))
                    .corner_radius(6.)
                    .inner_margin(12)
                    .outer_margin(egui::Margin {
                        left: 24,
                        top: 4,
                        right: 0,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                        if in_window {
                            signing.show(ui, draw, cx)
                        } else {
                            // A host this old is signed in to with the script.
                            script(ui, draw, &signing.row)
                        }
                    })
                    .inner;
                match kept {
                    Kept::Open => {}
                    Kept::Closed => self.signing = None,
                    Kept::Signed => {
                        self.signing = None;
                        self.listed.reload();
                    }
                }
            }
        }
        self.signing_out.status(ui, theme);
        self.listed.pending.status(ui, theme);
        if parts::button(ui, theme, Weight::Plain, "Refresh", true) {
            self.listed.reload();
        }
    }
}

enum Kept {
    Open,
    Closed,
    Signed,
}

fn script(ui: &mut Ui, draw: &mut Draw<'_>, row: &BotConnector) -> Kept {
    let theme = draw.theme;
    parts::note(
        ui,
        theme,
        "Run this script in a terminal on the work machine to sign the bot in:",
    );
    ui.monospace(&row.sign_in);
    let mut kept = Kept::Open;
    ui.horizontal(|ui| {
        if parts::button(ui, theme, Weight::Plain, "Copy", true) {
            ui.ctx().copy_text(row.sign_in.clone());
            draw.out.push(Msg::Notice("Copied".into()));
        }
        if parts::button(ui, theme, Weight::Plain, "Close", true) {
            kept = Kept::Closed;
        }
    });
    kept
}

/// What the sign-in under way tells, from the task that runs it.
enum Heard {
    Started { url: String, listening: bool },
    Redirected(String),
    Failed(String),
}

/// The panel under a connector's row. Dropping it ends the listening.
struct SignIn {
    row: BotConnector,
    replace: bool,
    client_id: String,
    client_secret: String,
    pasted: String,
    step: Step,
    error: Option<String>,
    heard: Option<mpsc::Receiver<Heard>>,
    listening: Option<tokio::task::JoinHandle<()>>,
    finish: Pending,
    /// Where to go back to when finishing fails, and whether it was pasted.
    before: (Step, bool),
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.stop();
    }
}

impl SignIn {
    fn new(row: BotConnector) -> Self {
        Self {
            row,
            replace: false,
            client_id: String::new(),
            client_secret: String::new(),
            pasted: String::new(),
            step: Step::Guide,
            error: None,
            heard: None,
            listening: None,
            finish: Pending::default(),
            before: (Step::Guide, false),
        }
    }

    fn stop(&mut self) {
        if let Some(task) = self.listening.take() {
            task.abort();
        }
        self.heard = None;
    }

    /// Sends the client typed, when there is one, and begins the login. The
    /// secret goes no further than the first of these asks.
    fn start(&mut self, ctx: &egui::Context, draw: &Draw<'_>, cx: &Cx<'_>) {
        let state = draw.state;
        let client = match client_to_send(
            self.row.client,
            self.replace,
            &self.client_id,
            &self.client_secret,
        ) {
            Ok(client) => client,
            Err(text) => {
                self.error = Some(text.into());
                return;
            }
        };
        let (Some(link), Some(runtime)) = (state.link_in(cx.env).cloned(), &state.runtime) else {
            self.error = Some("This work host is not connected here.".into());
            return;
        };
        self.client_id.clear();
        self.client_secret.clear();
        parts::forget(ctx, secret_id(&self.row.id));
        self.error = None;
        self.step = Step::Starting;
        let (tx, rx) = mpsc::channel();
        self.heard = Some(rx);
        let (project, bot) = (cx.project.to_owned(), cx.bot.id.clone());
        let connector = self.row.id.clone();
        let ctx = ctx.clone();
        self.listening = Some(runtime.spawn(async move {
            let tell = |heard| {
                let _ = tx.send(heard);
                ctx.request_repaint();
            };
            let unconfirmed =
                |answer| failure(answer).unwrap_or("The work host did not confirm it".into());
            if let Some((client_id, client_secret)) = client {
                // A plain ask: a mutation would be journaled, with the secret.
                let answer = link.ask(client_ask(
                    &project,
                    &bot,
                    &connector,
                    client_id,
                    client_secret,
                ));
                match answer.await {
                    Answer::Done => {}
                    other => return tell(Heard::Failed(unconfirmed(other))),
                }
            }
            let answer = link.ask(Ask::StartBotConnectorLogin {
                project,
                bot,
                connector,
            });
            let url = match answer.await {
                Answer::BotConnectorLogin { authorize_url, .. } => authorize_url,
                other => return tell(Heard::Failed(unconfirmed(other))),
            };
            let listener = connector_callback::bind(&url).await;
            tell(Heard::Started {
                url,
                listening: listener.is_some(),
            });
            let Some(listener) = listener else {
                return;
            };
            tell(match listener.redirected(connector_callback::WAIT).await {
                Ok(redirected) => Heard::Redirected(redirected),
                Err(connector_callback::Ended::TimedOut) => Heard::Failed(
                    "No redirect came within ten minutes. Sign in again to retry.".into(),
                ),
                Err(connector_callback::Ended::Stopped) => {
                    Heard::Failed("The sign-in stopped listening.".into())
                }
            });
        }));
    }

    /// The work host takes `redirected` and the row becomes signed in.
    fn redirected(&mut self, draw: &Draw<'_>, cx: &Cx<'_>, redirected: String, pasted: bool) {
        self.before = (self.step.clone(), pasted);
        self.step = Step::Finishing;
        self.error = None;
        let ask = Ask::FinishBotConnectorLogin {
            project: cx.project.to_owned(),
            bot: cx.bot.id.clone(),
            connector: self.row.id.clone(),
            redirected,
        };
        self.finish.send(draw.state, cx.env, ask);
    }

    fn receive(&mut self, ctx: &egui::Context, draw: &Draw<'_>, cx: &Cx<'_>) {
        while let Some(heard) = self.heard.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match heard {
                Heard::Started { url, listening } => {
                    ctx.open_url(OpenUrl::new_tab(&url));
                    self.step = Step::Waiting { url, listening };
                }
                Heard::Redirected(address) => self.redirected(draw, cx, address, false),
                Heard::Failed(text) => {
                    self.error = Some(text);
                    self.step = Step::Guide;
                }
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) -> Kept {
        let theme = draw.theme;
        self.receive(ui.ctx(), draw, cx);
        if self.step == Step::Finishing {
            if self.finish.done() {
                draw.out.push(Msg::Notice("Signed in".into()));
                return Kept::Signed;
            }
            if !self.finish.busy() {
                // Refused: a wrong address pasted leaves the login waiting.
                let (before, pasted) = self.before.clone();
                self.step = after_failure(before, pasted);
            }
        }
        let found = tsumugi_model::connector::find(&self.row.id);
        let label = found
            .map_or(self.row.label.as_str(), |f| f.label)
            .to_owned();
        let redirect = tsumugi_model::connector::REDIRECT_URI;
        let mut kept = Kept::Open;
        match self.step.clone() {
            Step::Guide => {
                let registered = format!(
                    "Register an OAuth client of your own with {label}, and give it this \
                     redirect address:"
                );
                parts::note(ui, theme, &registered);
                ui.horizontal(|ui| {
                    ui.monospace(redirect);
                    if parts::button(ui, theme, Weight::Plain, "Copy", true) {
                        ui.ctx().copy_text(redirect.to_owned());
                        draw.out.push(Msg::Notice("Copied".into()));
                    }
                    if let Some(page) = found.map(|f| f.registration)
                        && parts::button(ui, theme, Weight::Plain, "Open registration page", true)
                    {
                        ui.ctx().open_url(OpenUrl::new_tab(page));
                    }
                });
                let hint = hint(&self.row.id);
                if !hint.is_empty() {
                    parts::note(ui, theme, hint);
                }
                if self.row.client {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.replace, false, "Use the kept client");
                        ui.radio_value(&mut self.replace, true, "Replace the client");
                    });
                }
                if !self.row.client || self.replace {
                    parts::field(ui, theme, cx.editing, "Client ID", &mut self.client_id, 1);
                    parts::secret_field(
                        ui,
                        theme,
                        cx.editing,
                        secret_id(&self.row.id),
                        "Client Secret",
                        &mut self.client_secret,
                    );
                    parts::note(
                        ui,
                        theme,
                        "The secret goes to the work host and nowhere else.",
                    );
                }
                ui.horizontal(|ui| {
                    if parts::button(ui, theme, Weight::Primary, "Sign in with browser", true) {
                        self.start(ui.ctx(), draw, cx);
                    }
                    if parts::button(ui, theme, Weight::Plain, "Cancel", true) {
                        kept = Kept::Closed;
                    }
                });
            }
            Step::Starting => {
                parts::note(ui, theme, "Starting the sign-in…");
                if parts::button(ui, theme, Weight::Plain, "Cancel", true) {
                    kept = Kept::Closed;
                }
            }
            Step::Waiting { url, listening } => {
                let waits = if listening {
                    "Waiting for the browser. Agree to the sign-in there; this window catches \
                     the redirect."
                } else {
                    "This window is not listening for the redirect (port 47293 may be busy). \
                     Agree to the sign-in in the browser, then paste the address it ends on below."
                };
                parts::note(ui, theme, waits);
                ui.horizontal(|ui| {
                    if parts::button(ui, theme, Weight::Plain, "Copy URL", true) {
                        ui.ctx().copy_text(url.clone());
                        draw.out.push(Msg::Notice("Copied".into()));
                    }
                    if parts::button(ui, theme, Weight::Plain, "Open again", true) {
                        ui.ctx().open_url(OpenUrl::new_tab(&url));
                    }
                });
                parts::field(
                    ui,
                    theme,
                    cx.editing,
                    "Or paste the address the browser ended on",
                    &mut self.pasted,
                    1,
                );
                ui.horizontal(|ui| {
                    let ready = !self.pasted.trim().is_empty();
                    if parts::button(
                        ui,
                        theme,
                        Weight::Primary,
                        "Finish with this address",
                        ready,
                    ) {
                        self.stop();
                        let address = std::mem::take(&mut self.pasted);
                        self.redirected(draw, cx, address.trim().to_owned(), true);
                    }
                    if parts::button(ui, theme, Weight::Plain, "Cancel", true) {
                        kept = Kept::Closed;
                    }
                });
            }
            Step::Finishing => parts::note(ui, theme, "Finishing the sign-in…"),
        }
        if let Some(error) = &self.error {
            parts::failed(ui, theme, error);
        }
        self.finish.status(ui, theme);
        if matches!(kept, Kept::Closed) {
            parts::forget(ui.ctx(), secret_id(&self.row.id));
        }
        kept
    }
}

/// Drops what egui kept of the client secrets' fields.
pub fn forget(ctx: &egui::Context) {
    for found in tsumugi_model::connector::CATALOG.iter() {
        parts::forget(ctx, secret_id(found.id));
    }
}

fn secret_id(connector: &str) -> egui::Id {
    egui::Id::unique(("connector-client-secret", connector))
}

fn client_ask(
    project: &str,
    bot: &str,
    connector: &str,
    client_id: String,
    client_secret: Secret,
) -> Ask {
    Ask::SetBotConnectorClient {
        project: project.to_owned(),
        bot: bot.to_owned(),
        connector: connector.to_owned(),
        client_id,
        client_secret,
    }
}
