//! Accessibility helpers backed by `Response::widget_info`.
//!
//! Every helper builds its `WidgetInfo` inside the lazy closure passed to
//! `Response::widget_info`. In `eframe` 0.38.1 / `egui` 0.38.1,
//! `ContextImpl::is_accesskit_enabled` starts `false` and is only switched on
//! when an assistive client triggers `InitialTreeRequested`, so when no screen
//! reader is connected `accesskit_node_builder` returns `None` immediately and
//! none of these closures allocate on idle frames.
use eframe::egui::{self, Response, Role, WidgetInfo};

// Vim navigation and the embedded editor own their keys. Giving their widgets
// egui keyboard focus would also redirect key events away from the application.
#[derive(Default)]
struct LogicalFocus(Option<egui::Id>);

impl egui::Plugin for LogicalFocus {
    fn debug_name(&self) -> &'static str {
        "LogicalFocus"
    }

    fn output_hook(&mut self, _: &egui::Context, output: &mut egui::FullOutput) {
        if let Some(id) = self.0.take()
            && let Some(update) = &mut output.platform_output.accesskit_update
            && update
                .tree
                .as_ref()
                .is_some_and(|tree| tree.root == update.focus)
            && update
                .nodes
                .iter()
                .any(|(node, _)| *node == id.accesskit_id())
        {
            update.focus = id.accesskit_id();
        }
    }
}

pub fn logical_focus(response: &Response) {
    if response
        .ctx
        .accesskit_node_builder(response.id, |_| ())
        .is_some()
    {
        response.ctx.plugin_or_default::<LogicalFocus>().lock().0 = Some(response.id);
    }
}

pub fn expanded(response: &Response, state: impl FnOnce() -> Option<bool>) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        if let Some(open) = state() {
            node.set_expanded(open);
        }
    });
}

/// A tree or agent row in the sidebar.
pub fn tree_row(response: &Response, selected: bool, name: &str, status: Option<&str>) {
    response.widget_info(|| match status {
        Some(word) if !word.is_empty() => {
            WidgetInfo::labeled(Role::TreeItem, true, format!("{name}, {word}"))
        }
        _ => WidgetInfo::labeled(Role::TreeItem, true, name),
    });
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_selected(selected));
}

/// A tab in the tab bar or sidebar panel switch.
pub fn tab(response: &Response, selected: bool, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, true, label));
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_selected(selected));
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
    logical_focus(response);
}

/// A confirmation dialog container.
pub fn alert_dialog(response: &Response, title: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::AlertDialog, true, title));
    logical_focus(response);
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
            expanded(&r, || panic!("inactive reader requested tree state"));
            logical_focus(&r);
        });
        assert!(output.platform_output.accesskit_update.is_none());
        assert!(ctx.plugin_opt::<LogicalFocus>().is_none());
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
            expanded(&row, || Some(true));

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
        let (_, row) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TreeItem)
            .unwrap();
        assert_eq!(row.is_selected(), Some(true));
        assert_eq!(row.is_expanded(), Some(true));
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, n)| *id == update.focus && n.role() == Role::Dialog)
        );
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Tab && n.is_selected() == Some(true))
        );
        assert!(has(Role::Tab, "Session 1"));
        assert!(has(Role::Article, "Assistant: Hello world"));
        assert!(has(Role::MultilineTextInput, "Prompt (INSERT)"));
        assert!(has(Role::Dialog, "Keyboard Shortcuts"));
        assert!(has(Role::Button, "Toggle sidebar"));
        output.textures_delta.clear();
    }
}
