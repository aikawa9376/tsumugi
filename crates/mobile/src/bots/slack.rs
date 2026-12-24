use tsumugi_core::slack::{person, refresh, status};
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{Answer, BOT_SLACK, Secret, SlackChange, SlackState, SlackStatus, Version};

pub(crate) fn supported(version: Version) -> bool {
    version >= BOT_SLACK
}

#[derive(Debug, uniffi::Record)]
pub struct SlackSender {
    pub member: String,
    pub label: String,
    pub age: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct BotSlackView {
    pub receive: Option<String>,
    pub disconnect: Option<String>,
    pub enabled: bool,
    pub status: String,
    pub failed: bool,
    pub refresh: bool,
    pub pending: Vec<SlackSender>,
    pub allowed: Vec<SlackSender>,
    pub hint: Option<String>,
    pub automatic_replies: bool,
    pub reply_note: String,
}

pub(crate) fn view(state: SlackState) -> BotSlackView {
    let sender = |id: &String, age| SlackSender {
        member: id.clone(),
        label: person(&state, id),
        age,
    };
    let now = now_ms();
    BotSlackView {
        receive: state
            .workspace
            .as_ref()
            .map(|w| format!("Receive messages from {w}")),
        disconnect: state.workspace.as_ref().map(|w| {
            format!("Disconnect from {w}? This removes both tokens and all sender permissions.")
        }),
        enabled: state.enabled,
        status: status(&state).into(),
        failed: matches!(state.status, SlackStatus::Failed(_)),
        refresh: refresh(&state),
        pending: state
            .pending
            .iter()
            .map(|p| {
                sender(
                    &p.member,
                    Some(ago(now.saturating_sub(p.received_ms as u64))),
                )
            })
            .collect(),
        allowed: state.allowed.iter().map(|id| sender(id, None)).collect(),
        hint: (state.allowed.is_empty() && state.pending.is_empty()).then(|| {
            "Send the app a direct message to request access. Requests appear here.".into()
        }),
        automatic_replies: state.automatic_replies,
        reply_note: if state.automatic_replies {
            "Only the answer the bot marks for Slack is posted to the original thread."
        } else {
            "Answers stay in Tsumugi."
        }
        .into(),
    }
}

// Tokens travel separately so generated Kotlin data classes cannot print them.
#[derive(uniffi::Enum)]
pub enum SlackAction {
    Connect,
    Remove,
    Enabled { on: bool },
    Allow { member: String },
    Ignore { member: String },
    Revoke { member: String },
    AutoReply { on: bool },
}

impl SlackAction {
    pub(crate) fn change(&self, app: &str, bot: &str) -> SlackChange {
        match self {
            Self::Connect => SlackChange::Connect {
                app_token: Secret::new(app.trim()),
                bot_token: Secret::new(bot.trim()),
            },
            Self::Remove => SlackChange::Remove,
            Self::Enabled { on } => SlackChange::Enabled(*on),
            Self::Allow { member } => SlackChange::Allow(member.clone()),
            Self::Ignore { member } => SlackChange::Ignore(member.clone()),
            Self::Revoke { member } => SlackChange::Revoke(member.clone()),
            Self::AutoReply { on } => SlackChange::AutoReply(*on),
        }
    }

    fn notice(&self) -> Option<String> {
        matches!(self, Self::Allow { .. }).then(|| {
            "Ask the sender to send the message again. The first message was not kept.".into()
        })
    }
}

#[derive(Debug, uniffi::Record)]
pub struct SlackOutcome {
    pub state: Option<BotSlackView>,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub recheck: bool,
}

pub(crate) fn outcome(action: &SlackAction, answer: Result<Answer, String>) -> SlackOutcome {
    let (state, notice, error, recheck) = match answer {
        Ok(Answer::BotSlack { state }) => (Some(view(state)), action.notice(), None, false),
        Ok(Answer::Failed { text }) => (None, None, Some(text), false),
        _ => (
            None,
            None,
            Some(
                "The work machine did not confirm the change. Checking Slack settings again."
                    .into(),
            ),
            true,
        ),
    };
    SlackOutcome {
        state,
        notice,
        error,
        recheck,
    }
}

#[uniffi::export]
pub fn slack_manifest(name: String) -> String {
    tsumugi_core::slack::manifest(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::{SlackPending, Version};

    #[test]
    fn slack_is_hidden_before_protocol_88() {
        assert!(!supported(Version(87)));
        assert!(supported(Version(88)));
    }

    #[test]
    fn only_the_selected_slack_sender_is_allowed() {
        let mut state = SlackState::default();
        for member in ["U1", "U2"] {
            state.pending.push(SlackPending {
                member: member.into(),
                channel: "D".into(),
                received_ms: 10,
            });
            state.names.insert(member.into(), "Pat".into());
        }
        let view = view(state);
        assert_eq!(view.pending[1].label, "Pat (U2)");
        let action = SlackAction::Allow {
            member: view.pending[1].member.clone(),
        };
        assert_eq!(action.change("", ""), SlackChange::Allow("U2".into()));
        assert!(action.notice().unwrap().contains("again"));
    }

    #[test]
    fn slack_tokens_are_trimmed_redacted_and_never_returned_on_uncertainty() {
        let change = SlackAction::Connect.change(" xapp-private ", " xoxb-private ");
        assert!(!format!("{change:?}").contains("private"));
        let SlackChange::Connect {
            app_token,
            bot_token,
        } = change
        else {
            panic!()
        };
        assert_eq!(app_token.expose(), "xapp-private");
        assert_eq!(bot_token.expose(), "xoxb-private");
        let result = outcome(&SlackAction::Connect, Err("xapp-private".into()));
        assert!(result.recheck);
        assert!(!format!("{result:?}").contains("private"));
    }

    #[test]
    fn slack_refresh_follows_recovery() {
        let mut state = SlackState {
            enabled: true,
            status: SlackStatus::Failed("Offline".into()),
            ..Default::default()
        };
        assert!(!view(state.clone()).refresh);
        state.retrying = true;
        assert!(view(state.clone()).refresh);
        state.enabled = false;
        assert!(!view(state).refresh);
    }
}
