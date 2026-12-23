use super::*;
use crate::overlay::{Holder, holder};
use crate::scenario::Scenario;
use crate::testing::{here, listing, session};
use tsumugi_model::{Key, Past};
use tsumugi_protocol::{Change, DetailsChange, VOICE_INPUT, Version};

fn code(code: &str) -> SessionCode {
    code.parse().unwrap()
}

fn coded(id: &str, own: &str) -> tsumugi_model::Session {
    let mut session = session(id).build();
    session.code = Some(code(own));
    session
}

fn window(version: Version) -> Scenario {
    Scenario::new()
        .event(listing([coded("reader", "f9vu")]).with(|work| {
            work.tree.local_issues = vec![
                serde_json::from_value(serde_json::json!({
                    "id": "i", "number": 1, "dir": "/r", "title": "Links", "body": "",
                    "state": "done", "session": null, "error": null,
                }))
                .unwrap(),
            ];
        }))
        .with_state(|state| state.hosts.own_mut().link = Link::Ready { version })
}

fn told(ready: bool) -> EndedSession {
    let resume = match ready {
        true => serde_json::json!({"state": "ready", "past": Past {
            id: "c1".into(), cwd: "/r".into(), ..Past::default() }}),
        false => serde_json::json!({"state": "refused", "why": "Gone"}),
    };
    serde_json::from_value(serde_json::json!({
        "code": "j2sd", "name": "Fix", "agent": "claude", "profile": "Claude Code",
        "cwd": "/r", "started_ms": 1, "end": "completed", "resume": resume,
        "issue": {"id": "i", "number": 1, "title": "Links"},
    }))
    .unwrap()
}

fn answer(asked: u64, answer: Answer) -> Msg {
    Msg::EndedRead {
        asked,
        answer: Box::new(answer),
    }
}

fn opened(ready: bool) -> Scenario {
    window(ENDED_SESSIONS)
        .send(Msg::EndedShow(here(), code("j2sd")))
        .send(answer(1, Answer::EndedSession(Box::new(told(ready)))))
}

#[test]
fn a_code_leads_to_its_listed_session_and_else_to_the_sheet() {
    let run = window(ENDED_SESSIONS).send(Msg::EndedShow(here(), code("f9vu")));
    assert_eq!(run.state().overlays.ended, None);
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(here(), "reader".into()))
    );

    let run = run.send(Msg::EndedShow(here(), code("j2sd")));
    assert_eq!(
        run.last_effects(),
        [Effect::AskEnded {
            environment: here(),
            code: code("j2sd"),
            asked: 1
        }]
    );
    assert_eq!(holder(run.state()), Some(Holder::Ended));
}

#[test]
fn a_host_that_cannot_tell_of_ended_sessions_is_not_asked() {
    let run = window(VOICE_INPUT).send(Msg::EndedShow(here(), code("j2sd")));
    assert_eq!(run.state().overlays.ended, None);
    assert!(matches!(run.last_effects(), [Effect::Notice(_)]));
}

#[test]
fn the_sheet_shows_only_the_answer_to_what_it_last_asked() {
    let run = window(ENDED_SESSIONS)
        .send(Msg::EndedShow(here(), code("k7f3")))
        .send(Msg::EndedShow(here(), code("j2sd")))
        .send(answer(1, Answer::Failed { text: "no".into() }));
    let read = |run: &Scenario| run.state().overlays.ended.as_ref().unwrap().read.clone();
    assert_eq!(read(&run), Read::Asked);
    let run = run.send(answer(2, Answer::Failed { text: "no".into() }));
    assert_eq!(read(&run), Read::Failed("no".into()));
    let run = run.send(Msg::HeldKey(Key::new("Enter")));
    assert_eq!(read(&run), Read::Asked);
    let closed = run.send(Msg::HeldKey(Key::new("Escape")));
    let late = closed.send(answer(3, Answer::EndedSession(Box::new(told(true)))));
    assert_eq!(late.state().overlays.ended, None);
}

#[test]
fn resuming_goes_on_with_the_conversation_and_does_nothing_where_it_cannot() {
    let run = opened(true).send(Msg::HeldKey(Key::new("Enter")));
    assert_eq!(run.state().overlays.ended, None);
    assert!(matches!(
        run.last_effects(),
        [Effect::Resume { past, .. }] if past.id == "c1"
    ));

    let run = opened(false).send(Msg::HeldKey(Key::new("Enter")));
    assert!(run.state().overlays.ended.is_some());
    assert_eq!(run.last_effects(), []);
}

#[test]
fn a_session_resumed_elsewhere_meanwhile_is_shown_and_not_resumed_twice() {
    let run = opened(true)
        .event(listing([coded("reader", "f9vu"), coded("again", "j2sd")]))
        .send(Msg::EndedResume);
    assert!(
        !run.last_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Resume { .. }))
    );
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(here(), "again".into()))
    );
}

#[test]
fn the_sheet_leads_to_its_issue_while_that_exists() {
    let run = opened(true);
    let sheet = run.state().overlays.ended.clone().unwrap();
    assert_eq!(issue(&sheet, &run.state().hosts).unwrap().number, 1);
    assert_eq!(issue(&sheet, &Hosts::default()), None);
    let run = run.send(Msg::EndedIssue);
    assert_eq!(run.state().overlays.ended, None);
    assert!(run.state().overlays.local_issues.is_some());
}

#[test]
fn a_conversation_links_the_listed_sessions_and_the_ended_ones_it_was_told_of() {
    let tab = Tab::Session(here(), "reader".into());
    let run = window(ENDED_SESSIONS).tell(Change::Details(DetailsChange::EndedCodes {
        session: "reader".into(),
        codes: [code("j2sd")].into(),
    }));
    let state = run.state();
    let known = known(&state.hosts, &state.hosts.readings(), &tab);
    assert_eq!(known.running, [code("f9vu")].into());
    assert_eq!(known.ended, [code("j2sd")].into());
}
