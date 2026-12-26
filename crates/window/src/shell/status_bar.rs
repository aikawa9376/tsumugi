//! The status bar: the mode the keys are in, what the window last said, and
//! the keys that matter where the keys are.

use dioxus::prelude::*;

use crate::bridge::AppCtx;
use crate::components::{Hint, KeyHint, Spacer};

pub(super) fn status_view(
    status: &tsumugi_core::chrome::StatusLine,
) -> (Option<String>, Option<tsumugi_core::content::Tab>) {
    (status.line.clone(), status.open.clone())
}

/// The bar with the mode chip, worded `mode` and styled by `class`, over the
/// status line the chrome holds; `hints` are the keys it lists, at its
/// end. `dialog` while the session in the console shows a dialog of its own.
#[component]
pub(crate) fn StatusBar(
    mode: String,
    class: &'static str,
    dialog: bool,
    hints: Vec<(Option<String>, String)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let status = use_memo(move || status_view(&app.chrome.read().status));
    let (line, open) = status();
    let band = match mode.as_str() {
        "CONSOLE" | "READ" | "VISUAL" => "footer operating",
        "DIRECT" | "NEXT" | "PASS" => "footer passing",
        _ => "footer",
    };
    rsx! {
        div { class: band,
            span { class: "mode-chip {class}", title: "{mode_tip(&mode, dialog)}", "{mode}" }
            if let Some(msg) = line {
                span { class: "footer-status", title: "{msg}", "{msg}" }
            }
            if let Some(tsumugi_core::content::Tab::Session(env, id)) = open {
                crate::components::Button {
                    kind: "compact",
                    onclick: move |_| app.dispatch(tsumugi_core::msg::Msg::ShowSession(env.clone(), id.clone())),
                    "Open"
                }
            }
            Spacer {}
            for (keys,label) in hints {
                if let Some(keys)=keys {
                    KeyHint { keys, does: label }
                } else {
                    Hint { "{label}" }
                }
            }
        }
    }
}

/// What the mode chip's word means, `dialog` while the session in the console
/// shows a dialog of Claude Code's own.
pub(crate) fn mode_tip(mode: &str, dialog: bool) -> &'static str {
    match mode {
        "PASS" if dialog => {
            "The session shows a dialog: every key goes to it, but Ctrl+q sequences, until it closes"
        }
        "TREE" => "The tree has the keys: j and k move, Enter opens. Ctrl+q l goes right",
        "DETAILS" => {
            "The details panel has the keys: j and k move or scroll, Enter opens, h goes back, 1, 2 and 3 show a sheet"
        }
        "REPEAT" => {
            "The last key pressed steps again alone, as do the keys beside it; any other key does what it does"
        }
        "CONSOLE" => "By default, arrows go to the agent, j and k read, and i writes a prompt",
        "VIEWER" => {
            "The viewer has the keys: j and k scroll, + and - zoom, q closes it. Ctrl+q h goes back to the tree"
        }
        "READ" | "VISUAL" => {
            "Vim's keys move, search, select and yank in the console; q or G shows its end, i types in it, Esc goes back to the prompt"
        }
        "PASS" => "Every key goes to the console's program, but Ctrl+q sequences",
        "DIRECT" => "Every key goes to the session until Esc. Ctrl+c sends Esc",
        "NEXT" => "The next key goes to the session as it is, whatever it is bound to",
        "PICK" => "Choosing where a session works: type to narrow, Enter chooses, Esc closes",
        "INSERT" => "Writing a prompt: Ctrl+Enter or Ctrl+s sends it, Esc stops writing",
        "NORMAL" => "The prompt takes Vim commands: i writes again, Ctrl+q k goes up",
        _ => "The prompt is Neovim; this is its mode",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_tip_explains_the_arrow_keys() {
        assert!(mode_tip("CONSOLE", false).contains("arrows"));
    }

    #[test]
    fn passing_keys_to_a_dialog_of_claude_code_s_says_so_in_the_mode_tip() {
        assert!(mode_tip("PASS", true).contains("dialog"));
        assert!(!mode_tip("PASS", false).contains("dialog"));
    }
}
