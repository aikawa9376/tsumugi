use super::*;
use egui::{Event, ImeEvent, Key, Modifiers};

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

#[test]
fn confirmation_is_consumed_even_when_enter_arrives_before_commit() {
    let mut events = vec![
        press(Key::Enter),
        Event::Ime(ImeEvent::Commit("日本語".into())),
    ];
    let mut input = input::Input::default();
    input.guard(&mut events, Instant::now());
    assert!(matches!(
        events.as_slice(),
        [Event::Ime(ImeEvent::Commit(_))]
    ));
}

#[test]
fn a_late_confirmation_does_not_swallow_a_subsequent_enter() {
    let now = Instant::now();
    let mut input = input::Input::default();
    let mut events = vec![Event::Ime(ImeEvent::Commit("文".into()))];
    input.guard(&mut events, now);
    let mut late = vec![press(Key::Enter)];
    input.guard(&mut late, now + Duration::from_millis(30));
    assert!(late.is_empty());
    let mut next = vec![press(Key::Enter)];
    input.guard(&mut next, now + Duration::from_millis(80));
    assert_eq!(next.len(), 1);
}

#[test]
fn vim_keys_keep_case_modifiers_and_dom_arrow_names() {
    let m = Modifiers::default();
    assert_eq!(input::key(Key::J, m), tsumugi_model::Key::new("j"));
    assert_eq!(
        input::key(Key::K, Modifiers { shift: true, ..m }),
        tsumugi_model::Key::new("K").shift()
    );
    assert_eq!(
        input::key(Key::ArrowLeft, Modifiers { ctrl: true, ..m }),
        tsumugi_model::Key::new("ArrowLeft").ctrl()
    );
}

#[test]
fn preview_only_forwards_subscription_requests() {
    use tsumugi_protocol::Request;
    assert!(client::allowed(&Request::Snapshot));
    assert!(!client::allowed(&Request::Relist));
}

#[test]
fn snapshot_publishes_work_and_details_separately() {
    let mut client = client::State::default();
    let snapshot = tsumugi_protocol::testing::snapshot().build();
    let id = client.view.hosts.environment.clone();
    client.dispatch(tsumugi_core::msg::Msg::Host {
        environment: id.clone(),
        event: tsumugi_protocol::Event::Snapshot(Box::new(snapshot.clone())),
    });
    client.publish();
    assert_eq!(client.readings.get(&id), Some(&snapshot.details));
    assert_eq!(client.hosts.work(&id), Some(&snapshot.without_details()));
}
