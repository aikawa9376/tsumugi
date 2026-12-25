//! The asks a home screen widget makes of a bot by its address, gated on the
//! work host advertising protocol version 92 (`BOT_WIDGET`).

use super::*;

const TOO_OLD: &str = "Update Tsumugi on the work machine to use the bot widget";

/// Reading changes nothing, so it is asked as it is.
pub(crate) async fn read(
    remote: &Remote,
    identity: &RemoteInfo,
    project: String,
    bot: String,
    still_current: impl FnOnce() -> bool,
) -> Result<BotLatestReply, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) || !still_current() {
        return Err("The selection or connection changed".into());
    }
    if !hello.supports_bot_widget(work.version) {
        return Err(TOO_OLD.into());
    }
    let ask = Ask::ReadBotLatestReply { project, bot };
    match work.ask(ask).await.map_err(|error| error.to_string())? {
        Answer::BotLatestReply(read) => Ok(*read),
        Answer::Failed { text } => Err(text),
        _ => Err("The work machine answered something else".into()),
    }
}

pub(crate) async fn prompt(
    remote: &Remote,
    identity: &RemoteInfo,
    project: String,
    bot: String,
    text: String,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !hello.supports_bot_widget(work.version) {
            return Err(not_sent(TOO_OLD));
        }
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::PromptBot { project, bot, text }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => delivered(status),
        Err(outcome) => outcome,
    }
}

/// The host names the session it typed into rather than saying only that it did.
fn delivered(status: MutationState) -> Outcome {
    match status {
        MutationState::Result { answer } if matches!(*answer, Answer::BotChat { .. }) => {
            Outcome::Sent
        }
        status => settled(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(answer: Answer) -> Outcome {
        delivered(MutationState::Result {
            answer: Box::new(answer),
        })
    }

    #[test]
    fn a_message_is_sent_only_where_the_host_names_the_session_or_says_done() {
        let named = Answer::BotChat {
            session: "a".into(),
        };
        assert_eq!(answered(named), Outcome::Sent);
        assert_eq!(answered(Answer::Done), Outcome::Sent);
        let failed = Answer::Failed {
            text: "waits".into(),
        };
        assert!(matches!(answered(failed), Outcome::Refused { .. }));
        assert!(matches!(
            delivered(MutationState::Unknown),
            Outcome::Unknown { .. }
        ));
    }
}
