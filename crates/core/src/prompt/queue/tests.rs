use tsumugi_model::{Agent, State};
use tsumugi_protocol::{ConversationRead, DetailsChange};

use super::*;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listing, session, session_tab, show};

fn read(queued: &[&str]) -> DetailsChange {
    DetailsChange::Conversation {
        session: "a".into(),
        conversation: ConversationRead {
            id: "c".into(),
            queued: queued.iter().map(|q| q.to_string()).collect(),
            ..Default::default()
        },
    }
}

/// A window showing the console of the session `a` of `agent` in `state`,
/// with `queued` read as waiting for it.
fn shown(agent: Agent, state: State, queued: &[&str]) -> Scenario {
    Scenario::new()
        .event(listing([session("a")
            .session_id("c")
            .agent(agent)
            .state(state)]))
        .send(show(session_tab("a")))
        .tell(read(queued))
}

fn card_of(run: &Scenario) -> Option<QueueCard> {
    // Held apart, as the window holds them.
    let hosts = &run.state().hosts;
    card(
        &hosts.without_details(),
        &hosts.readings(),
        &run.state().prompt,
        &session_tab("a"),
    )
}

#[test]
fn the_card_lists_what_waits_and_is_not_there_with_nothing_waiting() {
    let run = shown(Agent::Codex, State::Working, &[]);
    assert_eq!(card_of(&run), None);
    let run = run.tell(read(&["next", "then"]));
    let card = card_of(&run).unwrap();
    assert_eq!(card.queued, ["next", "then"]);
    assert!(card.send_now);
    assert!(!card.sending);
    assert_eq!(card.failed, None);
}

#[test]
fn claude_s_queue_is_not_listed_once_its_turn_is_over() {
    assert_eq!(card_of(&shown(Agent::Claude, State::Done, &["next"])), None);
    assert!(card_of(&shown(Agent::Codex, State::Done, &["next"])).is_some());
}

#[test]
fn an_agent_with_no_key_to_stop_a_turn_is_offered_no_send_now() {
    let card = card_of(&shown(Agent::Cursor, State::Working, &["next"])).unwrap();
    assert!(!card.send_now);
}

#[test]
fn send_now_asks_once_while_under_way() {
    let ask = Effect::SendQueuedNow {
        tab: session_tab("a"),
        session: "a".into(),
        agent: Agent::Codex,
    };
    let run =
        shown(Agent::Codex, State::Working, &["next"]).send(Msg::SendQueuedNow(session_tab("a")));
    assert_eq!(run.last_effects(), std::slice::from_ref(&ask));
    assert!(card_of(&run).unwrap().sending);
    let run = run.send(Msg::SendQueuedNow(session_tab("a")));
    assert_eq!(run.last_effects(), []);
    let run = run.send(Msg::QueuedNowAnswered {
        tab: session_tab("a"),
        failed: None,
    });
    let card = card_of(&run).unwrap();
    assert!(!card.sending);
    assert_eq!(card.failed, None);
}

#[test]
fn a_send_that_fails_says_why_until_it_is_tried_again_or_what_waited_has_gone() {
    let failed = || {
        shown(Agent::Codex, State::Working, &["next"])
            .send(Msg::SendQueuedNow(session_tab("a")))
            .send(Msg::QueuedNowAnswered {
                tab: session_tab("a"),
                failed: Some("the agent did not stop".into()),
            })
    };
    assert_eq!(
        card_of(&failed()).unwrap().failed.as_deref(),
        Some("the agent did not stop")
    );
    let again = failed().send(Msg::SendQueuedNow(session_tab("a")));
    assert_eq!(card_of(&again).unwrap().failed, None);
    let gone = failed().tell(read(&["another"]));
    assert_eq!(card_of(&gone).unwrap().failed, None);
}

#[test]
fn a_prompt_to_a_working_session_the_host_queues_for_is_asked_of_the_host() {
    let goes = |agent, state, queued: &[&str]| {
        let run = shown(agent, state, queued);
        let hosts = &run.state().hosts;
        goes_to_host_queue(
            &hosts.without_details(),
            &hosts.readings(),
            &session_tab("a"),
            agent,
        )
    };
    assert!(goes(Agent::Codex, State::Working, &[]));
    assert!(!goes(Agent::Codex, State::Done, &[]));
    // Behind those still waiting.
    assert!(goes(Agent::Codex, State::Done, &["next"]));
    assert!(!goes(Agent::Claude, State::Working, &["next"]));
    let run = shown(Agent::Codex, State::Working, &[]);
    assert!(!goes_to_host_queue(
        &run.state().hosts,
        &run.state().hosts.readings(),
        &crate::content::Tab::draft(here(), std::path::PathBuf::from("/r")),
        Agent::Codex
    ));
}

#[test]
fn a_console_is_not_read_as_a_conversation_for_its_queue() {
    let sight = crate::settle::sight(
        shown(Agent::Codex, State::Working, &["next"]).state(),
        &here(),
    );
    assert!(sight.conversations.is_empty());
    assert!(sight.questions.contains("a"));
}
