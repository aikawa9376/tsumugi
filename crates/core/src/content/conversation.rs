//! The conversation and console are two views of the same session.

use super::{ContentView, Tab};
use crate::effect::Effect;
use crate::state::ViewState;

pub(crate) const CONVERSATION_TAIL: usize = 200;

// A turn boundary can leave us with more than we asked for. Leave room
// for the turn to continue without changing the request on each append.
fn further_back(held: usize) -> usize {
    let mut wanted = CONVERSATION_TAIL;
    while wanted * 2 < held * 3 {
        wanted *= 2;
    }
    wanted
}

pub fn conversation_earlier(read: &tsumugi_protocol::TranscriptRead) -> Option<usize> {
    (read.before > 0).then(|| further_back(read.messages.len()))
}

pub(crate) fn read_earlier(state: &mut ViewState, tab: Tab, messages: usize) {
    if let Tab::Session(environment, id) = &tab
        && let Some((_, session)) = state.hosts.session(environment, id)
        && state.content.conversation(&tab)
    {
        let (_, wanted) = state
            .content
            .conversation_tails
            .entry(tab)
            .or_insert_with(|| (session.session_id.clone(), CONVERSATION_TAIL));
        *wanted = messages.max(*wanted);
    }
}

pub fn conversation_read<'a>(
    hosts: &'a crate::host::Hosts,
    tab: &Tab,
) -> Option<&'a tsumugi_protocol::TranscriptRead> {
    let Tab::Session(environment, _) = tab else {
        return None;
    };
    transcript_in(hosts, hosts.whole(environment), tab)
}

/// [`conversation_read`] where the hosts are held apart from what their work
/// read for the details, `readings`.
pub fn conversation_read_joined<'a>(
    hosts: &'a crate::host::Hosts,
    readings: &'a crate::host::Readings,
    tab: &Tab,
) -> Option<&'a tsumugi_protocol::TranscriptRead> {
    let Tab::Session(environment, _) = tab else {
        return None;
    };
    transcript_in(hosts, hosts.joined(environment, readings), tab)
}

fn transcript_in<'a>(
    hosts: &'a crate::host::Hosts,
    work: Option<crate::host::Work<'a>>,
    tab: &Tab,
) -> Option<&'a tsumugi_protocol::TranscriptRead> {
    let Tab::Session(environment, id) = tab else {
        return None;
    };
    let session = hosts.session(environment, id)?.1;
    work?
        .details
        .sessions
        .get(id)?
        .transcript
        .as_ref()
        .filter(|read| read.id == session.session_id)
}

impl ContentView {
    pub fn conversation(&self, tab: &Tab) -> bool {
        self.conversations.contains(tab)
    }

    pub fn reading_conversation(&self) -> bool {
        self.active().is_some_and(|tab| self.conversation(tab))
    }
}

pub(crate) fn show_conversation(state: &mut ViewState, tab: Tab, shown: bool) -> Vec<Effect> {
    if !matches!(tab, Tab::Session(..)) || !state.content.windows.shows_anywhere(&tab) {
        return Vec::new();
    }
    if shown {
        state.content.conversations.insert(tab);
        state.console.direct = false;
        state.console.send_next = false;
        state.console.pending.clear();
        if state.console.reading {
            state.console.reading = false;
            return vec![Effect::ConsoleLive];
        }
    } else {
        state.content.conversations.remove(&tab);
        state.content.conversation_tails.remove(&tab);
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Action;
    use crate::content::{Axis, Opening};
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::{here, listed, listing, session, session_tab, show};

    #[test]
    fn earlier_skips_steps_already_covered_by_a_long_turn() {
        assert_eq!(
            [200, 201, 266, 267, 400, 800].map(further_back),
            [400, 400, 400, 800, 800, 1600]
        );
        assert_eq!(conversation_earlier(&Default::default()), None);
    }

    fn reading(id: &str) -> Msg {
        Msg::SessionConversation {
            tab: session_tab(id),
            shown: true,
        }
    }

    fn back(id: &str, messages: usize) -> Msg {
        Msg::ConversationEarlier {
            tab: session_tab(id),
            messages,
        }
    }

    fn tails(run: &Scenario) -> std::collections::BTreeMap<String, usize> {
        crate::settle::sight(run.state(), &here()).tails
    }

    #[test]
    fn board_cards_ask_only_for_recent_messages() {
        let run = Scenario::new()
            .event(listing([
                session("a").state(tsumugi_model::State::Working),
                session("b").state(tsumugi_model::State::Done),
            ]))
            .send(show(Tab::Board(here())));
        assert_eq!(tails(&run), [("a".into(), 200), ("b".into(), 200)].into());
    }

    fn start() -> Scenario {
        Scenario::new()
            .event(listing([
                session("a").cwd("/r").session_id("old"),
                session("b").cwd("/r"),
            ]))
            .send(show(session_tab("a")))
            .send(reading("a"))
    }

    #[test]
    fn reading_back_only_grows_the_shown_conversation_until_it_is_left_or_cleared() {
        let run = start();
        assert_eq!(tails(&run)["a"], 200);
        let run = run.send(back("a", 800)).send(back("a", 400));
        assert_eq!(tails(&run)["a"], 800);
        let run = run
            .send(show(session_tab("b")))
            .send(back("a", 800))
            .send(show(session_tab("a")));
        assert_eq!(tails(&run)["a"], 200);
        let run = run.send(back("a", 400)).send(Msg::SessionConversation {
            tab: session_tab("a"),
            shown: false,
        });
        assert!(tails(&run).is_empty());
        let run = run.send(reading("a"));
        assert_eq!(tails(&run)["a"], 200);
        let run = run
            .send(back("a", 400))
            .tell(tsumugi_protocol::TreeChange::Listed {
                listed: Box::new(
                    listed()
                        .session(session("a").cwd("/r").session_id("new"))
                        .build(),
                ),
            });
        assert_eq!(tails(&run)["a"], 200);
    }

    #[test]
    fn split_conversations_read_back_independently_and_closing_one_forgets_its_depth() {
        let run = start()
            .send(Msg::Show {
                thing: session_tab("b"),
                place: None,
                how: Some(Opening::Split(Axis::Row)),
            })
            .send(reading("b"))
            .send(back("a", 400))
            .send(back("b", 800));
        assert_eq!(tails(&run), [("a".into(), 400), ("b".into(), 800)].into());
        let run = run.send(Msg::Window(Action::WindowQuit));
        assert_eq!(tails(&run), [("a".into(), 400)].into());
        assert!(
            !run.state()
                .content
                .conversation_tails
                .contains_key(&session_tab("b"))
        );
    }
}
