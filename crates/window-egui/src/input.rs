use std::time::{Duration, Instant};

use eframe::egui::{Event, ImeEvent, Key, Modifiers};

#[derive(Default)]
pub struct Input {
    composing: bool,
    ended: Option<Instant>,
}

impl Input {
    pub fn guard(&mut self, events: &mut Vec<Event>, now: Instant) {
        // Backends can deliver the confirming key before or just after the commit.
        let mut guarded = self.composing
            || events.iter().any(|e| {
                matches!(e, Event::Ime(ImeEvent::Commit(_)))
                    || matches!(e,Event::Ime(ImeEvent::Preedit{text,..}) if !text.is_empty())
            });
        events.retain(|event| {
            match event {
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    if self.composing && text.is_empty() {
                        self.ended = Some(now);
                    }
                    self.composing = !text.is_empty();
                    guarded |= self.composing;
                }
                Event::Ime(ImeEvent::Commit(_)) => {
                    self.composing = false;
                    self.ended = Some(now);
                }
                Event::Key {
                    key: Key::Enter | Key::Escape,
                    pressed: true,
                    ..
                } => {
                    return !guarded
                        && !self
                            .ended
                            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(80));
                }
                _ => {}
            }
            true
        });
    }
}

/// Whether `event` is a modifier or a lock key of its own. It is no input to
/// the core: a keyboard's custom Escape key taps Control before each Escape,
/// and two of them are still a pair.
pub fn modifier(event: &Event) -> bool {
    use Key::{
        AltLeft, AltRight, CapsLock, ControlLeft, ControlRight, NumLock, ScrollLock, ShiftLeft,
        ShiftRight, SuperLeft, SuperRight,
    };
    matches!(
        event,
        Event::Key {
            key: AltLeft
                | AltRight
                | CapsLock
                | ControlLeft
                | ControlRight
                | NumLock
                | ScrollLock
                | ShiftLeft
                | ShiftRight
                | SuperLeft
                | SuperRight,
            ..
        }
    )
}

pub fn key(key: Key, m: Modifiers) -> tsumugi_model::Key {
    let name = match key {
        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
            format!("Arrow{}", key.name())
        }
        Key::Space => " ".into(),
        Key::Minus => "-".into(),
        Key::Quote => "'".into(),
        _ if !m.shift && key.name().len() == 1 => key.name().to_ascii_lowercase(),
        _ => key.symbol_or_name().into(),
    };
    tsumugi_model::Key {
        key: name,
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        meta: m.mac_cmd,
    }
}

pub fn message(code: Key, m: Modifiers) -> tsumugi_core::msg::Msg {
    use tsumugi_core::msg::Msg;
    if m == Modifiers::default()
        && let Ok(n @ 1..=9) = code.name().parse::<usize>()
    {
        return Msg::TabShow(n - 1);
    }
    Msg::Key {
        key: key(code, m),
        probe: Box::default(),
    }
}
