//! Publishes where this window's keys go (docs/spec/input-context.md).

use dioxus::prelude::*;
pub(crate) use tsumugi_window_shared::input_context::Publisher;
use tsumugi_window_shared::input_context::{Running, page_target};

pub(crate) fn use_input_context(ui: &crate::shell::Ui, focused: Signal<bool>) {
    let publisher = use_context_provider(Publisher::default);
    let running = use_hook({
        let publisher = publisher.clone();
        move || {
            std::rc::Rc::new(Running::start(
                publisher,
                &tokio::runtime::Handle::current(),
            ))
        }
    });
    // Tao may terminate the process without dropping the virtual DOM.
    dioxus::desktop::use_wry_event_handler(move |event, _| {
        if matches!(event, dioxus::desktop::tao::event::Event::LoopDestroyed) {
            running.stop();
        }
    });
    // Routing uses pane presence, never its changing cells or mouse mode.
    let has_pane = use_memo({
        let ui = ui.clone();
        move || {
            let _ = ui.local.frame.read();
            let _ = ui.app.content.read();
            ui.active_pane().is_some()
        }
    });
    use_effect({
        let ui = ui.clone();
        move || {
            let _ = (
                has_pane(),
                ui.local.attached.read(),
                ui.consoles.nvim.read(),
                ui.consoles.reader.read(),
            );
            let target = ui.app.input_target(&ui.probe());
            publisher.update(page_target(target, ui.app.chrome.read().focused, focused()));
        }
    });
}
