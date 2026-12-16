//! Searching the official MCP registry, from the work host.

use dioxus::prelude::*;
use tsumugi_protocol::{McpCandidate, McpField, McpOption, McpOptionSource};

use super::State;
use super::form::Form;
use super::search::Phase;
use crate::components::{Button, SettingGroup};

/// How long typing stops before the query is asked.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

/// What an option is, and where it comes from.
fn option_label(option: &McpOption) -> String {
    match &option.source {
        McpOptionSource::Remote { transport } => format!("Remote server ({transport})"),
        McpOptionSource::Package { registry_type } => format!("Package ({registry_type})"),
    }
}

/// The headers or variables an option takes, as a line.
fn fields_text(fields: &[McpField]) -> Option<String> {
    if fields.is_empty() {
        return None;
    }
    let each: Vec<String> = fields
        .iter()
        .map(|field| {
            let mut notes = Vec::new();
            if field.required {
                notes.push("required");
            }
            if field.secret {
                notes.push("secret");
            }
            if notes.is_empty() {
                field.name.clone()
            } else {
                format!("{} ({})", field.name, notes.join(", "))
            }
        })
        .collect();
    Some(format!("Takes {}", each.join(", ")))
}

#[component]
pub(super) fn Registry() -> Element {
    let state = use_context::<State>();
    let search = state.search.read().clone();
    let loading = search.phase == Phase::Loading;
    let more = search.phase == Phase::LoadingMore;
    let nothing = search.found_nothing();
    rsx! {
        SettingGroup { title: "Official registry",
            div { class: "settings-row",
                div { class: "settings-row-label",
                    "Search"
                    div { class: "settings-hint",
                        "The work host searches the official MCP registry. Finding a server adds nothing; you review it first."
                    }
                }
                div { class: "settings-row-control",
                    input {
                        class: "settings-command mcp-wide",
                        r#type: "text",
                        aria_label: "Search the official MCP registry",
                        placeholder: "github, filesystem, …",
                        value: "{search.query}",
                        oninput: move |e| {
                            let mut search = state.search;
                            let generation = search.write().typed(e.value());
                            spawn(async move {
                                tokio::time::sleep(PAUSE).await;
                                state.run_search(generation);
                            });
                        },
                        onkeydown: move |e: Event<KeyboardData>| {
                            if e.key() == Key::Enter {
                                let generation = state.search.peek().generation();
                                state.run_search(generation);
                            }
                        },
                    }
                }
            }
            if let Some(hint) = search.hint() {
                div { class: "settings-row",
                    div { class: "settings-hint", role: "status", "{hint}" }
                }
            }
            if loading {
                div { class: "settings-row", role: "status", "Searching…" }
            }
            if let Some(text) = search.error.clone() {
                div { class: "settings-row", p { class: "settings-error mcp-problem", role: "alert", "{text}" } }
            }
            if nothing {
                div { class: "settings-row", role: "status", "Nothing found for this search." }
            }
            for candidate in search.results.iter() {
                Candidate { key: "{candidate.name}@{candidate.version}", candidate: candidate.clone() }
            }
            if search.next.is_some() {
                div { class: "settings-row",
                    Button {
                        disabled: more,
                        onclick: move |_| state.more_results(),
                        if more { "Loading…" } else { "Load more" }
                    }
                }
            }
        }
    }
}

#[component]
fn Candidate(candidate: McpCandidate) -> Element {
    let state = use_context::<State>();
    let title = candidate
        .title
        .clone()
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| candidate.name.clone());
    let repository = candidate
        .repository
        .clone()
        .filter(|url| url.starts_with("https://"));
    rsx! {
        div { class: "mcp-entry mcp-candidate",
            div { class: "settings-row",
                div { class: "settings-row-label",
                    div { class: "mcp-name",
                        "{title}"
                        span { class: "login-standing", "{candidate.version}" }
                    }
                    if title != candidate.name {
                        div { class: "settings-hint mcp-target", "{candidate.name}" }
                    }
                    if !candidate.description.is_empty() {
                        div { class: "settings-hint", "{candidate.description}" }
                    }
                    if let Some(url) = candidate.repository.clone() {
                        div { class: "settings-hint mcp-target", "{url}" }
                    }
                }
                if let Some(url) = repository {
                    div { class: "settings-row-control",
                        Button { onclick: move |_| crate::settings_window::run_open(&url), "Open repository" }
                    }
                }
            }
            for (at, option) in candidate.options.iter().enumerate() {
                div { key: "{at}", class: if option.draft.is_some() { "mcp-option" } else { "mcp-option unsupported" },
                    div { class: "mcp-option-text",
                        div { "{option_label(option)}" }
                        div { class: "settings-hint mcp-target", "{option.target}" }
                        if let Some(fields) = fields_text(&option.fields) {
                            div { class: "settings-hint", "{fields}" }
                        }
                        if let Some(why) = option.unsupported.clone() {
                            div { class: "settings-hint", "Cannot be added: {why}" }
                        }
                    }
                    if let Some(draft) = option.draft.clone() {
                        Button {
                            onclick: move |_| state.open_form(Form::from_draft(&draft)),
                            "Add"
                        }
                    } else {
                        Button {
                            disabled: true,
                            title: option.unsupported.clone().unwrap_or_default(),
                            onclick: |_| {},
                            "Add"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, required: bool, secret: bool) -> McpField {
        McpField {
            name: name.into(),
            description: String::new(),
            required,
            secret,
            default: None,
        }
    }

    #[test]
    fn an_option_says_what_it_is_and_what_it_takes() {
        let option = |source| McpOption {
            source,
            target: "t".into(),
            version: None,
            fields: vec![],
            draft: None,
            unsupported: None,
        };
        assert_eq!(
            option_label(&option(McpOptionSource::Remote {
                transport: "streamable-http".into()
            })),
            "Remote server (streamable-http)"
        );
        assert_eq!(
            option_label(&option(McpOptionSource::Package {
                registry_type: "npm".into()
            })),
            "Package (npm)"
        );
        assert_eq!(fields_text(&[]), None);
        assert_eq!(
            fields_text(&[field("TOKEN", true, true), field("MODE", false, false)]).as_deref(),
            Some("Takes TOKEN (required, secret), MODE")
        );
    }
}
