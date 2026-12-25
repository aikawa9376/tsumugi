//! What a home screen widget calls: a bot by its address, over a watch of the
//! machine that may show only its session states.

use super::*;
use crate::manage;

/// How a bot's Home Chat stands and what it said last.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
// The bindings take no boxed field.
#[expect(clippy::large_enum_variant)]
pub enum BotReplyOutcome {
    Read {
        /// None while no Home Chat is listed.
        chat: Option<SessionEntry>,
        reply: Option<String>,
    },
    Failed {
        why: String,
    },
}

#[uniffi::export]
impl Phone {
    /// Called off the main thread.
    pub fn read_bot_reply(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> BotReplyOutcome {
        let failed = |why: String| BotReplyOutcome::Failed { why };
        let Some(route) = watch.any_route(&generation) else {
            return failed(manage::DISCONNECTED.into());
        };
        let read = self.runtime.block_on(link::widget::read(
            &route.remote,
            &route.identity,
            target.project,
            target.bot,
            || watch.is_route(&generation, &route),
        ));
        match read {
            Ok(read) => BotReplyOutcome::Read {
                chat: read
                    .chat
                    .and_then(|chat| sessions::notification_sessions(&[chat]).pop()),
                reply: read.reply,
            },
            Err(why) => failed(why),
        }
    }

    /// Type the user's `text` to the bot, starting its Home Chat when none
    /// runs. It is never sent again. Called off the main thread.
    pub fn prompt_bot(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        text: String,
    ) -> ReplyOutcome {
        let Some(route) = watch.any_route(&generation) else {
            return ReplyOutcome::NotSent {
                why: manage::DISCONNECTED.into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::widget::prompt(
            &route.remote,
            &route.identity,
            target.project,
            target.bot,
            text,
            || watch.is_route(&generation, &route),
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }
}
