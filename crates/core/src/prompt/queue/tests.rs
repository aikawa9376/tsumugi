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
fn a_failure_is_still_told_after_another_tab_was_shown() {
    let run = shown(Agent::Codex, State::Working, &["next"])
        .send(Msg::SendQueuedNow(session_tab("a")))
        .tell(DetailsChange::SessionLeft {
            session: "a".into(),
        })
        .send(Msg::QueuedNowAnswered {
            tab: session_tab("a"),
            failed: Some("the agent did not stop".into()),
        })
        .tell(read(&["next"]));
    assert_eq!(
        card_of(&run).unwrap().failed.as_deref(),
        Some("the agent did not stop")
    );
}

#[test]
fn a_late_failure_belongs_only_to_the_message_sent() {
    let tab = session_tab("a");
    let sending =
        || shown(Agent::Codex, State::Working, &["one"]).send(Msg::SendQueuedNow(tab.clone()));
    let failure = || Msg::QueuedNowAnswered {
        tab: tab.clone(),
        failed: Some("the agent did not stop".into()),
    };
    for run in [
        sending().tell(read(&["two"])).send(failure()),
        sending()
            .send(failure())
            .tell(read(&[]))
            .tell(read(&["one"])),
        sending()
            .tell(read(&[]))
            .tell(read(&["one"]))
            .send(failure()),
    ] {
        let card = card_of(&run).unwrap();
        assert!(!card.sending);
        assert_eq!(card.failed, None);
    }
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

fn bot() -> Scenario {
    let mut bot = session("a")
        .session_id("c")
        .agent(Agent::Codex)
        .state(State::Working)
        .build();
    bot.started_as = Some("planner".into());
    Scenario::new()
        .event(tsumugi_protocol::Event::Welcome {
            version: tsumugi_protocol::BOT_SIDE_CHAT,
        })
        .event(listing([bot]))
        .send(show(session_tab("a")))
        .tell(DetailsChange::Conversation {
            session: "a".into(),
            conversation: ConversationRead {
                id: "c".into(),
                queued: vec!["one".into(), "two".into(), "three".into()],
                queued_ids: vec![None, Some(42)],
                ..Default::default()
            },
        })
}

#[test]
fn side_chat_needs_a_working_bot_and_a_negotiated_host_and_only_moves_identified_messages() {
    let run = bot();
    let card = card_of(&run).unwrap();
    assert_eq!(card.side_chats, [None, Some(42)]);
    let tab = session_tab("a");
    assert!(!offers_side_chat(
        &shown(Agent::Codex, State::Working, &[]).state().hosts,
        &tab
    ));
    assert!(offers_side_chat(&run.state().hosts.without_details(), &tab));
    let old = run.with_state(|s| {
        s.hosts.own_mut().link = crate::host::Link::Ready {
            version: tsumugi_protocol::Version(92),
        }
    });
    assert!(card_of(&old).unwrap().side_chats.is_empty());
    assert!(old.send(Msg::SideChat(tab, None)).last_effects().is_empty());
}

#[test]
fn side_chat_stays_in_place_and_cannot_be_started_twice_until_the_host_answers() {
    for item in [None, Some(42)] {
        let tab = session_tab("a");
        let ask = Msg::SideChat(tab.clone(), item);
        let run = bot().send(ask.clone());
        assert_eq!(run.last_effects(), [Effect::SideChat(tab.clone(), item)]);
        let focus = run.state().content.focus;
        let run = run.send(ask.clone());
        assert!(run.last_effects().is_empty());
        let run = run.send(Msg::SideChatAnswered(Err("busy".into())));
        assert_eq!(run.state().chrome.status.line.as_deref(), Some("busy"));
        assert!(
            run.last_effects()
                .iter()
                .all(|e| !matches!(e, Effect::PromptSent))
        );
        let run = run
            .send(ask)
            .send(Msg::SideChatAnswered(Ok(session_tab("b"))));
        assert_eq!(run.state().content.active(), Some(&tab));
        assert_eq!(run.state().content.focus, focus);
        assert_eq!(run.state().chrome.status.open, Some(session_tab("b")));
        assert_eq!(
            run.state().chrome.status.line.as_deref(),
            Some("Side chat started")
        );
        let run = run.send(Msg::Notice("later".into()));
        assert!(run.state().chrome.status.open.is_none());
    }
}

#[test]
fn sending_now_and_starting_a_side_chat_exclude_each_other() {
    let tab = session_tab("a");
    let send = Msg::SendQueuedNow(tab.clone());
    let side = Msg::SideChat(tab, Some(42));
    for (first, second) in [(send.clone(), side.clone()), (side, send)] {
        let run = bot().send(first);
        assert!(!run.last_effects().is_empty());
        assert!(run.send(second).last_effects().is_empty());
    }
}

#[test]
fn taking_a_queued_message_requires_support_and_excludes_other_actions() {
    let tab = session_tab("a");
    assert!(card_of(&bot()).unwrap().take_ids.is_empty());
    let run = || {
        bot().with_state(|s| {
            s.hosts.own_mut().link = crate::host::Link::Ready {
                version: tsumugi_protocol::TAKE_QUEUED,
            }
        })
    };
    assert_eq!(card_of(&run()).unwrap().take_ids[1], Some(42));
    let take = Msg::TakeQueued(tab.clone(), 42, true);
    for other in [
        Msg::SideChat(tab.clone(), Some(42)),
        Msg::SendQueuedNow(tab.clone()),
        take.clone(),
    ] {
        let busy = run().send(take.clone());
        assert!(!busy.last_effects().is_empty());
        assert!(busy.send(other.clone()).last_effects().is_empty());
        assert!(
            run()
                .send(other)
                .send(take.clone())
                .last_effects()
                .is_empty()
        );
    }
}

#[test]
fn editing_a_queued_message_appends_after_a_blank_line() {
    assert_eq!(edit_suffix("draft", "next"), "\n\nnext");
    assert_eq!(edit_suffix("", "next"), "next");
    assert_eq!(edit_suffix("draft", ""), "");
}
