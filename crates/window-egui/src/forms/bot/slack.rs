//! Messages of approved people in Slack, delivered to this bot.
use super::Cx;
use crate::{
    forms::{
        parts::{self, Pending, Weight},
        read::Read,
    },
    sidebar::Draw,
};
use eframe::egui::{self, OpenUrl, Ui};
use std::time::Duration;
use tsumugi_core::{
    msg::Msg,
    slack::{manifest, person, refresh, status},
};
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{Answer, Ask, Secret, SlackChange, SlackState, SlackStatus};

#[derive(Default)]
pub struct Slack {
    read: Read<SlackState>,
    change: Pending,
    allowing: bool,
    confirm: bool,
    app_token: String,
    bot_token: String,
}

fn token_ids() -> [egui::Id; 2] {
    [
        egui::Id::unique("slack-app-token"),
        egui::Id::unique("slack-bot-token"),
    ]
}

/// Drops what egui kept of the two tokens' fields.
pub fn forget(ctx: &egui::Context) {
    for id in token_ids() {
        parts::forget(ctx, id);
    }
}

impl Slack {
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        if let Some(answer) = self.change.receive()
            && let Answer::BotSlack { state } = answer
        {
            self.read.value = Some(state);
            if self.allowing {
                draw.out.push(Msg::Notice(
                    "Ask the sender to send the message again. The first message was not kept."
                        .into(),
                ));
            }
        }
        let (project, bot) = (cx.project.to_owned(), cx.bot.id.clone());
        if !self.change.busy() {
            self.read.poll(
                ui.ctx(),
                state,
                cx.env,
                || Ask::ReadBotSlack { project, bot },
                |answer| match answer {
                    Answer::BotSlack { state } => Some(state),
                    _ => None,
                },
            );
        }
        if self.read.value.as_ref().is_some_and(refresh) {
            self.read.again(ui.ctx(), Duration::from_secs(5));
        }
        parts::section(ui, theme, "Slack messages");
        let busy = self.change.busy();
        let mut change = None;
        match self.read.value.clone() {
            None => parts::note(ui, theme, "Loading…"),
            Some(slack) => match &slack.workspace {
                None => change = self.setup(ui, draw, cx, busy),
                Some(workspace) => change = self.connected(ui, draw, &slack, workspace, busy),
            },
        }
        self.read.pending.status(ui, theme);
        self.change.status(ui, theme);
        if self.read.value.is_none() && parts::button(ui, theme, Weight::Plain, "Retry", true) {
            self.read.reload();
        }
        if let Some(change) = change {
            self.confirm = false;
            self.allowing = matches!(change, SlackChange::Allow(_));
            let ask = Ask::ChangeBotSlack {
                project: cx.project.to_owned(),
                bot: cx.bot.id.clone(),
                change,
            };
            self.change.send(state, cx.env, ask);
        }
    }

    fn connected(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        slack: &SlackState,
        workspace: &str,
        busy: bool,
    ) -> Option<SlackChange> {
        let theme = draw.theme;
        let mut change = None;
        let receive = format!("Receive messages from {workspace}");
        if let Some(on) = parts::toggle(ui, theme, &receive, "", slack.enabled, !busy) {
            change = Some(SlackChange::Enabled(on));
        }
        if matches!(slack.status, SlackStatus::Failed(_)) {
            parts::failed(ui, theme, status(slack));
        } else {
            parts::note(ui, theme, status(slack));
        }
        if !slack.pending.is_empty() {
            parts::note(ui, theme, "Waiting for approval");
            for sender in &slack.pending {
                ui.horizontal_wrapped(|ui| {
                    ui.label(person(slack, &sender.member));
                    let since = now_ms().saturating_sub(sender.received_ms as u64);
                    parts::note(ui, theme, &ago(since));
                    if parts::button(ui, theme, Weight::Plain, "Allow", !busy) {
                        change = Some(SlackChange::Allow(sender.member.clone()));
                    }
                    if parts::button(ui, theme, Weight::Plain, "Ignore", !busy) {
                        change = Some(SlackChange::Ignore(sender.member.clone()));
                    }
                });
            }
        }
        if !slack.allowed.is_empty() {
            parts::note(ui, theme, "Allowed to message this bot");
            for member in &slack.allowed {
                ui.horizontal_wrapped(|ui| {
                    ui.label(person(slack, member));
                    if parts::button(ui, theme, Weight::Plain, "Remove", !busy) {
                        change = Some(SlackChange::Revoke(member.clone()));
                    }
                });
            }
        } else if slack.pending.is_empty() {
            parts::note(
                ui,
                theme,
                "Send the app a direct message to request access. Requests appear here.",
            );
        }
        let replies = if slack.automatic_replies {
            "Only the answer the bot marks for Slack is posted to the original thread."
        } else {
            "Answers stay in Tsumugi."
        };
        let auto = parts::toggle(
            ui,
            theme,
            "Reply in Slack automatically",
            replies,
            slack.automatic_replies,
            !busy,
        );
        if let Some(on) = auto {
            change = Some(SlackChange::AutoReply(on));
        }
        if self.confirm {
            let question = format!(
                "Disconnect from {workspace}? This removes both tokens and all sender permissions."
            );
            parts::note(ui, theme, &question);
            ui.horizontal(|ui| {
                if parts::button(ui, theme, Weight::Plain, "Cancel", true) {
                    self.confirm = false;
                }
                if parts::button(ui, theme, Weight::Danger, "Confirm disconnect", !busy) {
                    change = Some(SlackChange::Remove);
                }
            });
        } else if parts::button(ui, theme, Weight::Plain, "Disconnect", !busy) {
            self.confirm = true;
        }
        change
    }

    fn setup(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        cx: &mut Cx<'_>,
        busy: bool,
    ) -> Option<SlackChange> {
        let theme = draw.theme;
        parts::note(
            ui,
            theme,
            "Let approved people talk to this bot by direct message in Slack. Each bot needs its \
             own Slack app. Create an app from a manifest in Slack: paste the copied manifest and \
             install the app to your workspace.",
        );
        ui.horizontal(|ui| {
            if parts::button(ui, theme, Weight::Plain, "Copy manifest", true) {
                ui.ctx().copy_text(manifest(&cx.bot.name));
                draw.out.push(Msg::Notice("Manifest copied".into()));
            }
            if parts::button(ui, theme, Weight::Plain, "Open Slack apps", true) {
                ui.ctx()
                    .open_url(OpenUrl::new_tab("https://api.slack.com/apps"));
            }
        });
        parts::note(
            ui,
            theme,
            "In Basic Information, generate an app-level token with connections:write. Find the \
             bot token under OAuth & Permissions.",
        );
        let [app, bot] = token_ids();
        ui.add_enabled_ui(!busy, |ui| {
            parts::secret_field(
                ui,
                theme,
                cx.editing,
                app,
                "App-level token (xapp-)",
                &mut self.app_token,
            );
            parts::secret_field(
                ui,
                theme,
                cx.editing,
                bot,
                "Bot token (xoxb-)",
                &mut self.bot_token,
            );
        });
        let ready = !busy && !self.app_token.trim().is_empty() && !self.bot_token.trim().is_empty();
        let label = if busy { "Connecting…" } else { "Connect" };
        if !parts::button(ui, theme, Weight::Primary, label, ready) {
            return None;
        }
        let connect = SlackChange::Connect {
            app_token: Secret::new(self.app_token.trim()),
            bot_token: Secret::new(self.bot_token.trim()),
        };
        // Out of the fields as they go: nothing keeps them here.
        self.app_token.clear();
        self.bot_token.clear();
        forget(ui.ctx());
        Some(connect)
    }
}
