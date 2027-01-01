use crate::{
    client::State,
    input,
    theme::Theme,
    tokens::{radius, space},
};
use eframe::egui::{self, Event, Rect};
use tsumugi_core::{
    content::{self, WindowId},
    keymap::{Context, Step},
    msg::Msg,
    overlay::pane_hints::PaneHints,
};

/// A browser or text field would otherwise take the window prefix and its continuation.
pub(crate) fn window_key(state: &mut State, event: &Event) -> bool {
    let Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    else {
        return false;
    };
    let view = &state.view;
    if view.console.direct || view.console.send_next || view.floating.focused {
        return false;
    }
    let key = input::key(*key, *modifiers);
    let pending = &view.console.pending;
    if !pending.first().unwrap_or(&key).ctrl
        || (pending.is_empty()
            && view
                .chrome
                .keymap
                .resolve(&[Context::Global], pending, &key)
                != Step::Wait)
    {
        return false;
    }
    state.dispatch(Msg::Key {
        key,
        probe: Box::default(),
    });
    true
}

/// Keep only events that cannot act on a pane behind the badges.
pub(crate) fn retain(event: &Event, out: &mut Vec<Msg>) -> bool {
    match event {
        Event::Key {
            key,
            modifiers,
            pressed: true,
            repeat: false,
            ..
        } if !input::modifier(event) => {
            out.push(Msg::HeldKey(input::key(*key, *modifiers)));
        }
        Event::PointerButton { pressed: true, .. }
        | Event::MouseWheel { .. }
        | Event::Cut
        | Event::Copy
        | Event::Paste(_)
        | Event::WindowFocused(false) => {
            out.push(Msg::HeldKey(tsumugi_model::Key::new("Escape")));
            return matches!(event, Event::WindowFocused(false));
        }
        Event::Text(_) | Event::Ime(_) | Event::Key { .. } | Event::PointerButton { .. } => {}
        _ => return true,
    }
    false
}

pub(crate) fn dispatch(ctx: &egui::Context, state: &mut State, messages: Vec<Msg>) {
    let before = state.view.content.windows.focused_window();
    for msg in messages {
        state.dispatch(msg);
    }
    if before != state.view.content.windows.focused_window()
        && let Some(id) = ctx.memory(|m| m.focused())
    {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
}

pub(super) fn paint(
    ui: &egui::Ui,
    area: Rect,
    panes: &[(WindowId, content::Rect)],
    hints: &PaneHints,
    theme: &Theme,
) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("pane-hints"),
    ));
    let scale = ui.ctx().pixels_per_point();
    let ink = theme.var("--on-accent");
    let font = egui::FontId::monospace(space::XXL);
    let mut panes = panes.iter();
    for (id, label) in hints.remaining() {
        let Some((_, rect)) = panes.find(|(window, _)| *window == id) else {
            break;
        };
        let rect = super::split::bounds(area, *rect);
        let paint = painter.with_clip_rect(rect);
        let text = paint.layout_no_wrap(label.to_ascii_uppercase(), font.clone(), ink);
        let origin = rect.center() - text.size() / 2.;
        let snap = |v: f32| (v * scale).round() / scale;
        let at = egui::pos2(snap(origin.x), snap(origin.y));
        let badge = Rect::from_min_size(at, text.size()).expand2(egui::vec2(space::LG, space::SM));
        paint.rect_filled(badge, radius::SM, theme.var("--accent"));
        paint.galley(at, text, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};
    use tsumugi_core::content::{Axis, Tab};
    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn pane_hints_take_keys_from_fields_and_discard_pointer_presses() {
        let mut state = State::default();
        let env = state.view.hosts.environment.clone();
        state
            .view
            .content
            .windows
            .open(Tab::Terminal(env.clone(), 1));
        let first = state.view.content.windows.focused_window();
        state
            .view
            .content
            .windows
            .split(Axis::Row, Tab::Terminal(env, 2));
        // What was changed by hand above settles first.
        state.dispatch(Msg::Focus(content::Area::Sidebar));
        for event in [
            press(Key::Q, Modifiers::CTRL),
            press(Key::W, Modifiers::NONE),
        ] {
            assert!(
                window_key(&mut state, &event),
                "{event:?} {:?}",
                state.view.console
            );
        }
        assert!(state.view.overlays.pane_hints.is_some());
        let mut messages = vec![];
        assert!(!retain(&press(Key::A, Modifiers::NONE), &mut messages));
        assert!(!retain(&Event::Text("a".into()), &mut messages));
        for msg in messages {
            state.dispatch(msg);
        }
        assert_eq!(state.view.content.windows.focused_window(), first);
        let mut messages = vec![];
        assert!(!retain(
            &Event::PointerButton {
                pos: egui::Pos2::ZERO,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE
            },
            &mut messages
        ));
        assert!(matches!(messages.as_slice(), [Msg::HeldKey(k)] if k.key == "Escape"));
    }
}
