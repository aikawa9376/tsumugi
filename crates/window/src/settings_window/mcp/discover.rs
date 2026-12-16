//! What the user's other tools already have, listed on request.

use dioxus::prelude::*;
use tsumugi_protocol::{DiscoveredMcpServer, McpTarget};

use super::form::Form;
use super::found;
use super::{Scan, State};
use crate::components::{Button, SettingGroup};

/// Where a found server goes, as a line.
fn target_text(target: &McpTarget) -> String {
    match target {
        McpTarget::Remote { url } => url.clone(),
        McpTarget::Stdio { command_line } => command_line.clone(),
    }
}

/// Whether the file that has it says it is on.
fn enabled_text(enabled: Option<bool>) -> Option<&'static str> {
    enabled.map(|on| if on { "on there" } else { "off there" })
}

#[component]
pub(super) fn Others() -> Element {
    let state = use_context::<State>();
    let scan = (state.scan)();
    let scanning = scan == Scan::Scanning;
    rsx! {
        SettingGroup { title: "Found on this machine",
            div { class: "settings-row",
                div { class: "settings-row-label",
                    "Servers your other tools have"
                    div { class: "settings-hint",
                        "Looks in the files of Claude Code, Codex, Cursor, OpenCode and Antigravity on the work machine. Nothing is changed in them, and no value is read: only names."
                    }
                }
                div { class: "settings-row-control",
                    Button {
                        disabled: scanning,
                        onclick: move |_| state.scan_others(),
                        if scanning { "Scanning…" } else if scan == Scan::Idle { "Scan" } else { "Scan again" }
                    }
                }
            }
            match scan {
                Scan::Idle | Scan::Scanning => rsx! {},
                Scan::Failed(text) => rsx! {
                    div { class: "settings-row", p { class: "settings-error mcp-problem", role: "alert", "Could not look: {text}" } }
                },
                Scan::Done { found, problems, truncated } => rsx! {
                    if found.is_empty() && problems.is_empty() {
                        div { class: "settings-row", role: "status", "No servers found." }
                    }
                    for group in found::groups(&found, &problems) {
                        div { key: "{group.label}{group.path}", class: "mcp-entry",
                            div { class: "settings-row mcp-source",
                                div { class: "settings-row-label",
                                    div { class: "mcp-name", "{group.label}" }
                                    div { class: "settings-hint mcp-target", "{group.path}" }
                                }
                            }
                            if let Some(problem) = group.problem {
                                p { class: "settings-error mcp-problem", "Could not be read: {problem}" }
                            }
                            for server in group.servers.iter().copied() {
                                Found { key: "{server.name}", server: server.clone() }
                            }
                        }
                    }
                    if truncated {
                        div { class: "settings-row settings-hint",
                            "More places were known than were looked in, so this list may be missing some."
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn Found(server: DiscoveredMcpServer) -> Element {
    let state = use_context::<State>();
    let entries = (!server.entries.is_empty()).then(|| server.entries.join(", "));
    let template = server.clone();
    rsx! {
        div { class: "mcp-option",
            div { class: "mcp-option-text",
                div { class: "mcp-name",
                    "{server.name}"
                    if let Some(text) = enabled_text(server.enabled) {
                        span { class: "login-standing", "{text}" }
                    }
                    if server.kept {
                        span { class: "login-standing in", "already in Tsumugi" }
                    }
                }
                div { class: "settings-hint mcp-target", "{target_text(&server.target)}" }
                if let Some(entries) = entries {
                    div { class: "settings-hint", "Names: {entries}" }
                }
            }
            Button {
                title: "Open the form with these names and no values; nothing is written to the other tool's file",
                onclick: move |_| state.open_form(Form::from_found(&template)),
                "Use as a template"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_server_says_where_it_goes_and_whether_its_file_has_it_on() {
        assert_eq!(
            target_text(&McpTarget::Remote {
                url: "https://x.example/mcp".into()
            }),
            "https://x.example/mcp"
        );
        assert_eq!(
            target_text(&McpTarget::Stdio {
                command_line: "npx -y a".into()
            }),
            "npx -y a"
        );
        assert_eq!(enabled_text(Some(true)), Some("on there"));
        assert_eq!(enabled_text(Some(false)), Some("off there"));
        assert_eq!(enabled_text(None), None);
    }
}
