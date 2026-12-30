//! Publishes where this window's keys go (docs/spec/input-context.md).
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{
    console::{InputTarget, input_target},
    content::Area,
    msg::Msg,
};
use tsumugi_window_shared::input_context::{Publisher, Running, page_target};

#[derive(Default)]
struct Feed {
    publisher: Publisher,
    running: Option<Running>,
}

pub fn part() -> Box<dyn Part> {
    Box::<Feed>::default()
}

impl Part for Feed {
    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        if self.running.is_none()
            && let Some(runtime) = &draw.state.runtime
        {
            self.running = Some(Running::start(self.publisher.clone(), runtime));
        }
        // A field, a menu and a page have keys of their own.
        let own = ctx.text_edit_focused()
            || egui::Popup::is_any_open(ctx)
            || crate::browser::has_keys(&draw.state.view);
        self.publisher.update(target(draw.state, !own));
    }
}

/// Where a key pressed now goes; `routed` while it reaches the core.
pub fn target(state: &State, routed: bool) -> InputTarget {
    let view = &state.view;
    // Until its Neovim runs the prompt is a field.
    let prompt = view.content.focus != Area::Prompt || crate::conversation::types(state);
    let mut key = Msg::Key {
        key: tsumugi_model::Key::new("Escape"),
        probe: Box::default(),
    };
    state.terminals.probe_message(view, &mut key);
    let Msg::Key { probe, .. } = key else {
        unreachable!("made above")
    };
    page_target(
        input_target(view, &probe),
        view.chrome.focused,
        routed && prompt,
    )
}
