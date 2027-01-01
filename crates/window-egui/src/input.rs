use std::time::{Duration, Instant};

use eframe::egui::{Event, Id, ImeEvent, Key, Modifiers, Rect, StrokeKind, Ui};

#[derive(Default)]
pub struct Input {
    composing: bool,
    tabbed: bool,
    ended: Option<Instant>,
}

impl Input {
    fn review_key(
        &mut self,
        map: &tsumugi_core::keymap::Keymap,
        context: tsumugi_core::keymap::Context,
        code: Key,
        modifiers: Modifiers,
        focused: bool,
    ) -> bool {
        use tsumugi_core::keymap::{Context, Step};
        self.tabbed = match code {
            Key::Tab if modifiers == Modifiers::NONE || modifiers == Modifiers::SHIFT => matches!(
                map.resolve(&[context, Context::Global], &[], &key(code, modifiers)),
                Step::Nothing
            ),
            Key::Enter | Key::Space if modifiers == Modifiers::NONE => self.tabbed && focused,
            _ => false,
        };
        self.tabbed
    }

    /// Whether egui is to have `event`, when it is for the controls of a review.
    pub fn review_control(
        &mut self,
        view: &tsumugi_core::state::ViewState,
        event: &Event,
        ctx: &eframe::egui::Context,
    ) -> Option<bool> {
        use tsumugi_core::{
            content::{Area, Tab},
            keymap::Context,
        };
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            if matches!(event, Event::PointerButton { pressed: true, .. }) {
                self.tabbed = false;
            }
            return None;
        };
        let context = match (view.content.focus, view.content.active()) {
            (Area::Console, Some(Tab::Diff { .. })) => Context::Viewer,
            (Area::Console, Some(Tab::GitHub { .. })) => Context::GitHub,
            _ => {
                self.tabbed = false;
                return None;
            }
        };
        let focused = ctx.memory(|m| m.focused());
        let controls = ctx.data(|d| d.get_temp::<Vec<Id>>(controls_id()));
        let controls = controls.unwrap_or_default();
        let at = focused.and_then(|id| controls.iter().position(|c| *c == id));
        if !self.review_key(&view.chrome.keymap, context, *key, *modifiers, at.is_some()) {
            return None;
        }
        if *key != Key::Tab {
            return Some(true);
        }
        // egui would walk every control of the window, from the header on.
        if let Some(next) = beside(controls.len(), at, modifiers.shift) {
            ctx.memory_mut(|m| m.request_focus(controls[next]));
            ctx.request_repaint();
        }
        Some(false)
    }

    #[cfg(test)]
    pub fn guard(&mut self, events: &mut Vec<Event>, now: Instant) {
        self.guard_keys(events, now, None);
    }

    pub fn guard_keys(
        &mut self,
        events: &mut Vec<Event>,
        now: Instant,
        map: Option<&tsumugi_core::keymap::Keymap>,
    ) {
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
                    key: code,
                    modifiers,
                    pressed: true,
                    ..
                } if guarded
                    && modifiers.alt
                    && map.is_some_and(|m| m.prefix(&key(*code, *modifiers))) =>
                {
                    return false;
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

fn controls_id() -> Id {
    Id::unique("review controls")
}

/// The control Tab goes to of `count`, around the ends.
fn beside(count: usize, at: Option<usize>, back: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match (at, back) {
        (None | Some(0), true) => last,
        (Some(at), true) => at - 1,
        (Some(at), false) if at < last => at + 1,
        (_, false) => 0,
    })
}

/// Keeps which controls of the review just drawn in `pane` Tab goes through.
pub fn keep_controls(ui: &Ui, pane: Rect) {
    let layer = ui.layer_id();
    let controls: Vec<Id> = ui.ctx().viewport(|v| {
        let drawn = v.this_pass.widgets.get_layer(layer);
        drawn
            .filter(|w| {
                w.enabled
                    && w.sense.is_focusable()
                    && w.sense.senses_click()
                    && w.interact_rect.is_positive()
                    && pane.contains_rect(w.interact_rect)
            })
            .map(|w| w.id)
            .collect()
    });
    let focused = ui.ctx().memory(|m| m.focused());
    if let Some(id) = focused.filter(|id| controls.contains(id))
        && let Some(r) = ui.ctx().read_response(id)
        && !r.sense.senses_drag()
    {
        let accent = ui.visuals().selection.stroke.color;
        ui.painter()
            .rect_stroke(r.interact_rect, 4., (1., accent), StrokeKind::Inside);
    }
    ui.data_mut(|d| d.insert_temp(controls_id(), controls));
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

#[test]
fn tab_goes_round_the_controls_of_a_review() {
    assert_eq!(beside(0, None, false), None);
    assert_eq!(beside(3, None, false), Some(0));
    assert_eq!(beside(3, None, true), Some(2));
    assert_eq!(beside(3, Some(1), false), Some(2));
    assert_eq!(beside(3, Some(2), false), Some(0));
    assert_eq!(beside(3, Some(0), true), Some(2));
}

#[test]
fn tab_reaches_review_buttons_without_taking_enter_from_diff_editing() {
    use tsumugi_core::keymap::{Context, Keymap};
    let map = Keymap::defaults();
    for context in [Context::Viewer, Context::GitHub] {
        let mut input = Input::default();
        let mut pass =
            |key, focused| input.review_key(&map, context, key, Modifiers::NONE, focused);
        assert!(!pass(Key::Enter, true));
        assert!(pass(Key::Tab, false));
        assert!(pass(Key::Enter, true));
        assert!(pass(Key::Space, true));
        assert!(!pass(Key::J, true));
        assert!(!pass(Key::Enter, true));
    }
}

#[test]
fn the_last_switcher_modifier_can_be_released_with_shift_still_down() {
    assert!(switcher_released(Modifiers::CTRL, Modifiers::SHIFT));
    assert!(switcher_released(
        Modifiers {
            mac_cmd: true,
            ..Default::default()
        },
        Modifiers::NONE
    ));
    assert!(!switcher_released(
        Modifiers::CTRL | Modifiers::ALT,
        Modifiers::ALT
    ));
    assert!(!switcher_released(Modifiers::SHIFT, Modifiers::NONE));
}

pub fn switcher_released(before: Modifiers, after: Modifiers) -> bool {
    let held = |m: Modifiers| m.ctrl || m.alt || m.mac_cmd || m.command;
    held(before) && !held(after)
}
