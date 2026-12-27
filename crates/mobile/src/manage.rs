//! What the Skills and MCP servers pages of the phone share: how the work
//! host's reaction to an ask is told, and what the core holds between asks.
//!
//! The core holds the last list read of each page and, for skills, the
//! proposals it showed, so that the screen sends the name of what it means
//! and never the text of what is to be done. What is held belongs to one
//! connection: a different one starts with nothing.

use tsumugi_protocol::Answer;

use crate::link::manage::Sent;
use crate::mcp_servers::McpState;
use crate::skills::SkillsState;

/// What the pages say when the connection they were shown is gone.
pub(crate) const DISCONNECTED: &str = "The work machine is disconnected";

/// What the pages say when the connection changed during an ask.
pub(crate) const CHANGED: &str = "The connection changed while the request was made";

/// What the work host's reaction to an ask comes to, once the route it was
/// sent on has been checked again.
#[derive(Debug)]
pub(crate) enum Reached {
    Answer(Answer),
    /// The work host does not advertise the asks; none was sent.
    Unsupported,
    /// Nothing is known to have been done, and why.
    Failed(String),
    /// A change may have reached the work host, whose answer was lost.
    Lost(String),
}

/// A read: an answer that came over a route that is no longer the live one is
/// not what the page shows.
pub(crate) fn reached_read(sent: Sent, current: bool) -> Reached {
    match sent {
        Sent::Unsupported => Reached::Unsupported,
        Sent::Unsent(why) | Sent::Lost(why) => Reached::Failed(why),
        Sent::Answer(_) if !current => Reached::Failed(CHANGED.into()),
        Sent::Answer(answer) => Reached::Answer(answer),
    }
}

/// A change: an answer that came is true whichever route is live now, and one
/// that did not come may still have been made.
pub(crate) fn reached_change(sent: Sent) -> Reached {
    match sent {
        Sent::Unsupported => Reached::Unsupported,
        Sent::Unsent(why) => Reached::Failed(why),
        Sent::Lost(why) => Reached::Lost(why),
        Sent::Answer(answer) => Reached::Answer(answer),
    }
}

/// What a page holds of the connection it is shown on.
#[derive(Default)]
pub(crate) struct Management {
    generation: String,
    pub skills: SkillsState,
    pub mcp: McpState,
    pub review: crate::review_resume::ReviewResumeHold,
}

impl Management {
    pub fn with_pages<R>(
        &mut self,
        generation: &str,
        live: Option<&str>,
        held: impl FnOnce(&mut Self) -> R,
    ) -> R {
        // Even a rejected read goes through its finish handler. Give a late
        // handler scratch space so it cannot reset the new connection's pages.
        if live.is_some_and(|current| current != generation) {
            return held(&mut Self::default());
        }
        held(self.of(generation))
    }

    /// What is held of the connection `generation`: nothing, when the one
    /// that held it is another.
    fn of(&mut self, generation: &str) -> &mut Self {
        if self.generation != generation {
            *self = Self {
                generation: generation.to_owned(),
                ..Self::default()
            };
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_read_cannot_discard_the_reconnected_pages() {
        let mut pages = Management::default();
        let list = tsumugi_protocol::McpServerList {
            revision: "fresh".into(),
            servers: Vec::new(),
            reserved: Vec::new(),
            agents: Vec::new(),
        };
        pages.with_pages("new", Some("new"), |m| {
            m.mcp
                .finish_read(Reached::Answer(Answer::McpServers(Box::new(list))))
        });
        pages.with_pages("old", Some("new"), |m| {
            m.skills.finish_read(Reached::Failed(CHANGED.into()))
        });
        assert_eq!(pages.of("new").mcp.page().unwrap().revision, "fresh");
    }

    #[test]
    fn a_read_answered_over_a_route_that_is_gone_is_not_shown() {
        assert!(matches!(
            reached_read(Sent::Answer(Answer::Done), true),
            Reached::Answer(Answer::Done)
        ));
        assert!(matches!(
            reached_read(Sent::Answer(Answer::Done), false),
            Reached::Failed(why) if why == CHANGED
        ));
        assert!(matches!(
            reached_read(Sent::Lost("hung up".into()), true),
            Reached::Failed(_)
        ));
    }

    #[test]
    fn a_change_whose_answer_was_lost_may_have_been_made_and_one_not_sent_was_not() {
        assert!(matches!(
            reached_change(Sent::Lost("hung up".into())),
            Reached::Lost(_)
        ));
        assert!(matches!(
            reached_change(Sent::Unsent("changed".into())),
            Reached::Failed(_)
        ));
        assert!(matches!(
            reached_change(Sent::Unsupported),
            Reached::Unsupported
        ));
    }
}
