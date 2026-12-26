//! The foot of the window: the status bar with the mode the keys are in and
//! the keys that matter where the keys are, from the bindings in force.

use dioxus::prelude::*;
use tsumugi_core::console::route::Footing;
use tsumugi_core::content::Area;
use tsumugi_core::keymap::footer::Window;

use super::Ui;
use super::status_bar::StatusBar;
use crate::input::{Answering, answering};

#[derive(Clone, PartialEq)]
struct FooterView {
    mode: String,
    class: &'static str,
    in_dialog: bool,
    hints: Vec<(Option<String>, String)>,
}

fn footer_view(
    window: Window<'_>,
    keymap: &tsumugi_core::keymap::Keymap,
    picking: bool,
    answer: Answering,
    reader_mode: Option<String>,
) -> FooterView {
    let area = window.content.focus;
    let (mut mode, class) = Footing {
        picking,
        area,
        shown: window.content.active(),
        direct: window.console.direct,
        next: window.console.send_next,
        answering: answer.answering,
        reading: reader_mode.as_deref(),
        prompt: window.prompt.mode,
        repeating: window.console.repeat.is_some(),
    }
    .mode();
    if area == Area::Sidebar
        && window.sidebar.panel == tsumugi_core::sidebar::Panel::Agents
        && mode == "TREE"
    {
        mode = "AGENTS".into();
    }
    FooterView {
        mode,
        class,
        in_dialog: answer.in_dialog,
        hints: window
            .hints(keymap)
            .into_iter()
            .map(|hint| (hint.keys, hint.label))
            .collect(),
    }
}

#[component]
pub(crate) fn Footer() -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let footer = use_memo(move || {
        let reader_mode = app.console.read().reading.then(|| {
            let _ = (ui.consoles.reader_frame)();
            (ui.consoles.reader)()
                .map(|r| r.state().mode().to_string())
                .unwrap_or_default()
        });
        footer_view(
            Window {
                content: &app.content.read(),
                sidebar: &app.sidebar.read(),
                tree: &app.tree.read(),
                console: &app.console.read(),
                prompt: &app.prompt.read(),
                details: &app.details.read(),
                hosts: &app.hosts.read(),
                readings: &app.readings.read(),
            },
            &app.chrome.read().keymap,
            app.picker.read().open.is_some(),
            answering(app),
            reader_mode,
        )
    });
    let FooterView {
        mode,
        class,
        in_dialog,
        hints,
    } = footer();
    rsx! { StatusBar { mode, class, dialog: in_dialog, hints } }
}

#[cfg(test)]
#[tokio::test]
async fn footer_redraws_ignore_tree_moves_in_console() {
    use crate::input::redraw::{check, select};
    check(
        |s| {
            let window = Window {
                content: &s.content,
                sidebar: &s.sidebar,
                tree: &s.tree,
                console: &s.console,
                prompt: &s.prompt,
                details: &s.details,
                hosts: &s.hosts,
                readings: &s.hosts.readings(),
            };
            (
                footer_view(
                    window,
                    &s.chrome.keymap,
                    false,
                    Answering {
                        session_shown: false,
                        in_dialog: false,
                        answering: false,
                    },
                    None,
                ),
                super::status_bar::status_view(&s.chrome.status),
            )
        },
        &[
            (|s| s.content.focus = Area::Console, 1),
            (select, 0),
            (
                |s| {
                    s.chrome.status.open = Some(tsumugi_core::content::Tab::Session(
                        s.hosts.environment.clone(),
                        "open".into(),
                    ))
                },
                1,
            ),
        ],
    );
}
