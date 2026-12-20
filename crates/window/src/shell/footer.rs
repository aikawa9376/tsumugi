//! The foot of the window: the status bar with the mode the keys are in and
//! the keys that matter where the keys are, from the bindings in force.

use dioxus::prelude::*;
use tsumugi_core::console::route::Footing;
use tsumugi_core::content::Area;
use tsumugi_core::keymap::footer::Window;

use super::Ui;
use super::status_bar::StatusBar;
use crate::components::{Hint, KeyHint};
use crate::input::{Answering, answering};

#[component]
pub(crate) fn Footer() -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let area = app.content.read().focus;
    let Answering {
        session_shown: _,
        in_dialog,
        answering,
    } = answering(app);
    let (reading, passing, repeating) = {
        let console = app.console.read();
        (console.reading, console.direct, console.repeat.is_some())
    };
    let reader_mode = reading.then(|| {
        let _ = (ui.consoles.reader_frame)();
        (ui.consoles.reader)()
            .map(|r| r.state().mode().to_string())
            .unwrap_or_default()
    });
    let active = app.content.read().active().cloned();
    // The picker holds every key while it is open, the console's too.
    let (mut mode, class) = Footing {
        picking: app.picker.read().open.is_some(),
        area,
        shown: active.as_ref(),
        direct: passing,
        answering,
        reading: reader_mode.as_deref(),
        prompt: app.prompt.read().mode,
        repeating,
    }
    .mode();
    let agents =
        area == Area::Sidebar && app.sidebar.read().panel == tsumugi_core::sidebar::Panel::Agents;
    if agents && mode == "TREE" {
        mode = "AGENTS".into();
    }
    let hints = Window {
        content: &app.content.read(),
        sidebar: &app.sidebar.read(),
        tree: &app.tree.read(),
        console: &app.console.read(),
        prompt: &app.prompt.read(),
        details: &app.details.read(),
        hosts: &app.hosts.read(),
        readings: &app.readings.read(),
    }
    .hints(&app.chrome.read().keymap);
    rsx! {
        StatusBar { mode, class, dialog: in_dialog,
            for hint in hints {
                if let Some(keys)=hint.keys {
                    KeyHint { keys, does: hint.label }
                } else {
                    Hint { "{hint.label}" }
                }
            }
        }
    }
}
