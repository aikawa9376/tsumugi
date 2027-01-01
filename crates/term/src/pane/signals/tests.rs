use super::*;
use crate::Palette;
use felis_protocol::messages::{AttentionSource, ClipboardSelection, ClipboardWrite, GridDims};

fn pane() -> State {
    State::new(
        GridDims {
            rows: 4,
            cols: 8,
            pixel_w: 0,
            pixel_h: 0,
        },
        Palette::default(),
        false,
        (8., 16.),
    )
}

fn copy(data: Vec<u8>) -> GridMsg {
    GridMsg::ClipboardSet {
        write: ClipboardWrite {
            selection: ClipboardSelection::CLIPBOARD,
            data,
        },
    }
}

#[test]
fn rehydration_restores_the_directory_without_copying_or_ringing() {
    let mut state = pane();
    for msg in [
        GridMsg::RehydrateBegin,
        GridMsg::Cwd {
            value: "file:///tmp".into(),
        },
        copy(b"old".to_vec()),
        GridMsg::Attention {
            source: AttentionSource::Bell,
        },
        GridMsg::RehydrateEnd,
    ] {
        assert!(state.grid(&msg));
    }
    let signals = state.take_signals();
    assert_eq!(signals.cwd.as_deref(), Some("file:///tmp"));
    assert!(!signals.attention);
    assert!(signals.clipboard.is_none());
    assert!(state.take_signals().cwd.is_none());
}

#[test]
fn live_bells_and_notifications_are_taken_once() {
    let mut state = pane();
    for source in [AttentionSource::Bell, AttentionSource::Notification] {
        assert!(state.grid(&GridMsg::Attention { source }));
        assert!(state.take_signals().attention);
        assert!(!state.take_signals().attention);
    }
}

#[test]
fn osc52_accepts_only_text_up_to_one_mib_and_keeps_the_last_write() {
    let mut state = pane();
    let limit = 1024 * 1024;
    for data in [vec![0xff], vec![b'a'; limit + 1], b"a\0b".to_vec()] {
        assert!(state.grid(&copy(data)));
        assert!(state.take_signals().clipboard.is_none());
    }
    assert!(state.grid(&copy(vec![b'a'; limit])));
    assert_eq!(state.take_signals().clipboard.unwrap().len(), limit);
    for text in ["one", "two"] {
        assert!(state.grid(&copy(text.as_bytes().to_vec())));
    }
    assert_eq!(state.take_signals().clipboard.as_deref(), Some("two"));
    assert!(state.take_signals().clipboard.is_none());
}

#[test]
fn observer_notifications_wake_only_the_matching_live_pane_once() {
    use felis_protocol::messages::{Notification, Urgency};
    let mut state = pane();
    let notification = NotifyToClientMsg::Event {
        session_id: 42,
        notification: Notification {
            title: None,
            body: "done".into(),
            urgency: Urgency::Normal,
        },
        notify_id: None,
        session_title: None,
        cwd: None,
        attached: true,
    };
    state.signal_wake = Some(Box::new(|| {}));
    state.notify(41, &notification);
    assert!(state.signal_waker().is_none());
    assert!(state.grid(&GridMsg::RehydrateBegin));
    state.notify(42, &notification);
    assert!(state.signal_waker().is_none());
    assert!(state.grid(&GridMsg::RehydrateEnd));
    state.notify(42, &notification);
    assert!(state.signal_waker().is_some());
    state.notify(42, &notification);
    assert!(state.signal_waker().is_none());
    assert!(state.take_signals().attention);
}

#[test]
fn rehydrated_titles_are_bounded_clean_and_can_be_cleared() {
    let mut state = pane();
    for msg in [
        GridMsg::RehydrateBegin,
        GridMsg::Title {
            value: format!(" \n\u{202e}{}", "猫".repeat(200)),
        },
        GridMsg::RehydrateEnd,
    ] {
        assert!(state.grid(&msg));
    }
    assert_eq!(state.signals.title.take(), Some("猫".repeat(128)));
    assert!(state.grid(&GridMsg::Title {
        value: "猫".repeat(130)
    }));
    assert!(state.signals.title.is_none());
    assert!(state.grid(&GridMsg::Title {
        value: String::new()
    }));
    assert_eq!(state.signals.title.as_deref(), Some(""));
}

#[test]
fn a_folder_and_a_title_told_together_wake_for_both() {
    use std::sync::{Arc, Mutex};
    let mut state = pane();
    let told = Arc::new(Mutex::new(Vec::new()));
    let wake = |what: &'static str| -> super::Wake {
        let told = told.clone();
        Box::new(move || told.lock().unwrap().push(what))
    };
    state.signal_wake = Some(wake("folder"));
    state.title_wake = Some(wake("title"));
    assert!(state.grid(&GridMsg::Cwd {
        value: "file:///work".into()
    }));
    state.signal_waker().unwrap()();
    assert!(state.grid(&GridMsg::Title {
        value: "make".into()
    }));
    state.signal_waker().unwrap()();
    assert_eq!(*told.lock().unwrap(), ["folder", "title"]);
}
