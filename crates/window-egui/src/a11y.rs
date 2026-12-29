//! Accessibility helpers backed by `Response::widget_info`.
//!
//! Every helper builds its `WidgetInfo` inside the lazy closure passed to
//! `Response::widget_info`. In `eframe` 0.38.1 / `egui` 0.38.1,
//! `ContextImpl::is_accesskit_enabled` starts `false` and is only switched on
//! when an assistive client triggers `InitialTreeRequested`, so when no screen
//! reader is connected `accesskit_node_builder` returns `None` immediately and
//! none of these closures allocate on idle frames.
use eframe::egui::{Response, Role, WidgetInfo};

/// A tree or agent row in the sidebar.
pub fn tree_row(response: &Response, selected: bool, name: &str, status: Option<&str>) {
    response.widget_info(|| match status {
        Some(word) if !word.is_empty() => {
            WidgetInfo::selected(Role::TreeItem, true, selected, format!("{name}, {word}"))
        }
        _ => WidgetInfo::selected(Role::TreeItem, true, selected, name),
    });
}

/// A tab in the tab bar or sidebar panel switch.
pub fn tab(response: &Response, selected: bool, label: &str) {
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
}

/// One entry in the conversation transcript.
pub fn entry(response: &Response, speaker: &str, text: &str) {
    response.widget_info(|| {
        let preview = summarize(text, 240);
        let label = if preview.is_empty() {
            speaker.to_owned()
        } else {
            format!("{speaker}: {preview}")
        };
        WidgetInfo::labeled(Role::Article, true, label)
    });
}

/// The prompt editor (embedded Neovim or fallback multiline text field).
pub fn prompt(response: &Response, enabled: bool, mode: Option<&str>) {
    response.widget_info(|| match mode {
        Some(mode) if !mode.is_empty() => WidgetInfo::labeled(
            Role::MultilineTextInput,
            enabled,
            format!("Prompt ({mode})"),
        ),
        _ => WidgetInfo::labeled(Role::MultilineTextInput, enabled, "Prompt"),
    });
}

/// A modal sheet or dialog container.
pub fn dialog(response: &Response, title: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, title));
}

/// A confirmation dialog container.
pub fn alert_dialog(response: &Response, title: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::AlertDialog, true, title));
}

/// A button, especially icon-only or symbol-only controls.
pub fn button(response: &Response, label: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
}

/// A button whose accessible name combines an action prefix with a target name,
/// formatted lazily only when a reader asks for it.
pub fn button_for(response: &Response, verb: &str, target: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("{verb} {target}")));
}

/// A toggle button that carries a pressed/selected state.
pub fn toggle(response: &Response, selected: bool, label: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
}

/// A single-line input field such as search or rename.
pub fn field(response: &Response, label: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, enabled, label));
}

/// Collapses whitespace and truncates `text` to at most `max_chars` characters
/// for a concise screen-reader summary.
fn summarize(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                space = true;
            }
            continue;
        }
        if count >= max_chars {
            out.push('…');
            break;
        }
        if space {
            out.push(' ');
            count += 1;
            space = false;
            if count >= max_chars {
                out.push('…');
                break;
            }
        }
        out.push(ch);
        count += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, RawInput, Rect, Sense, pos2, vec2};

    #[test]
    fn summarize_collapses_whitespace_and_truncates() {
        assert_eq!(summarize("  hello\n\tworld  ", 20), "hello world");
        assert_eq!(summarize("abcdef", 4), "abcd…");
        assert_eq!(summarize("   ", 10), "");
    }

    #[test]
    fn accesskit_stays_inactive_until_a_reader_requests_the_tree() {
        let ctx = Context::default();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let r = ui.allocate_rect(
                Rect::from_min_size(pos2(0., 0.), vec2(40., 20.)),
                Sense::click(),
            );
            button(&r, "Settings");
        });
        assert!(output.platform_output.accesskit_update.is_none());
        output.textures_delta.clear();
    }

    #[test]
    fn accesskit_exposes_names_and_roles_when_enabled() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let slot =
                |ui: &mut eframe::egui::Ui, sense| ui.allocate_exact_size(vec2(80., 24.), sense).1;
            let row = slot(ui, Sense::click());
            tree_row(&row, true, "main", Some("working"));
            let t = slot(ui, Sense::click());
            tab(&t, true, "Session 1");
            let msg = slot(ui, Sense::hover());
            entry(&msg, "Assistant", "Hello\nworld");
            let p = slot(ui, Sense::click());
            prompt(&p, true, Some("INSERT"));
            let dlg = slot(ui, Sense::hover());
            dialog(&dlg, "Keyboard Shortcuts");
            let icon = slot(ui, Sense::click());
            button(&icon, "Toggle sidebar");
        });
        let update = output
            .platform_output
            .accesskit_update
            .take()
            .expect("accesskit tree update emitted");
        let has = |role: Role, expected: &str| {
            update
                .nodes
                .iter()
                .any(|(_, node)| node.role() == role && node.label() == Some(expected))
        };
        assert!(has(Role::TreeItem, "main, working"));
        assert!(has(Role::Tab, "Session 1"));
        assert!(has(Role::Article, "Assistant: Hello world"));
        assert!(has(Role::MultilineTextInput, "Prompt (INSERT)"));
        assert!(has(Role::Dialog, "Keyboard Shortcuts"));
        assert!(has(Role::Button, "Toggle sidebar"));
        output.textures_delta.clear();
    }
}
