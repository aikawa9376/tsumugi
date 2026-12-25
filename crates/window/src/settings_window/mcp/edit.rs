//! The form a server is added and edited in.

use dioxus::prelude::*;
use tsumugi_model::mcp::{McpOrigin, McpScope};

use super::State;
use super::form::{Form, How, Kind, Line, SecretState};
use super::ops::Op;
use crate::components::{Button, Select, SettingGroup, SettingRow, Toggle, choices_of};

/// Change the form, if one is open.
fn edit(mut form: Signal<Option<Form>>, change: impl FnOnce(&mut Form)) {
    if let Some(form) = form.write().as_mut() {
        change(form);
    }
}

fn how_key(how: How) -> &'static str {
    match how {
        How::Plain => "plain",
        How::Secret => "secret",
        How::Inherit => "inherit",
    }
}

fn how_of(key: &str) -> How {
    match key {
        "secret" => How::Secret,
        "inherit" => How::Inherit,
        _ => How::Plain,
    }
}

#[component]
pub(super) fn FormPanel() -> Element {
    let state = use_context::<State>();
    let Some(form) = state.form.read().clone() else {
        return rsx! {};
    };
    let Some(list) = state.list.read().clone() else {
        return rsx! {};
    };
    let problems = form.problems(&list);
    let warnings = form.warnings();
    let refused = state
        .problems
        .read()
        .by_entry
        .get(&form.id)
        .cloned()
        .unwrap_or_default();
    let attempted = (state.attempted)();
    let busy = (state.busy)();
    let title = if form.is_new {
        "Add a server".to_owned()
    } else {
        format!("Edit {}", form.name.trim())
    };
    let signal = state.form;
    let remote = form.kind == Kind::Remote;
    let what = if remote {
        "Headers"
    } else {
        "Environment variables"
    };
    let how_choices = if remote {
        choices_of([("plain", "Plain value"), ("secret", "Secret")])
    } else {
        choices_of([
            ("plain", "Plain value"),
            ("secret", "Secret"),
            ("inherit", "From the work host's environment"),
        ])
    };
    let runs = if remote || form.command.trim().is_empty() {
        String::new()
    } else {
        format!(" Runs: {}", form.command_line())
    };
    let origin = super::ops::origin_text(&form.origin);
    let kinds = choices_of([("remote", "Remote server (address)"), ("stdio", "Command")]);
    let agents = list.agents.clone();
    rsx! {
        SettingGroup { title,
            if form.origin != McpOrigin::Custom {
                div { class: "settings-row",
                    div { class: "settings-hint",
                        "{origin}. What the registry says of itself is not verified by Tsumugi."
                    }
                }
            }
            SettingRow { label: "Name", hint: "What the agent calls it; its tools are mcp__name__…. Lower-case letters, digits, _ and -.",
                input {
                    class: "settings-command",
                    r#type: "text",
                    aria_label: "Server name",
                    value: "{form.name}",
                    oninput: move |e| edit(signal, |f| f.name = e.value()),
                }
            }
            SettingRow { label: "On", hint: "A server that is on is started with new sessions, once you have confirmed what it runs.",
                Toggle {
                    checked: form.enabled,
                    label: "On",
                    onchange: move |on| edit(signal, |f| f.enabled = on),
                }
            }
            SettingRow { label: "Kind", hint: "",
                Select {
                    label: "Kind",
                    value: if remote { "remote" } else { "stdio" },
                    choices: kinds,
                    onchange: move |key: String| edit(signal, |f| {
                        f.kind = if key == "stdio" { Kind::Stdio } else { Kind::Remote };
                    }),
                }
            }
            if remote {
                SettingRow { label: "Address", hint: "https, or http to this machine. No credentials in it: put them in a header.",
                    input {
                        class: "settings-command mcp-wide",
                        r#type: "text",
                        aria_label: "Server address",
                        placeholder: "https://example.com/mcp",
                        value: "{form.url}",
                        oninput: move |e| edit(signal, |f| f.url = e.value()),
                    }
                }
                SettingRow { label: "OAuth · {state.auth_label(&form.id)}", hint: "Set up sign-in after saving and confirming this address. Turn the server on first.",
                    if state.oauth {
                        Toggle {
                            label: "Sign in after saving",
                            checked: (state.setup)(),
                            disabled: !form.enabled,
                            onchange: move |on| { let mut setup = state.setup; setup.set(on); },
                        }
                        "Sign in after saving"
                    }
                }
            } else {
                SettingRow { label: "Command", hint: "The program an agent starts and talks to.",
                    input {
                        class: "settings-command mcp-wide",
                        r#type: "text",
                        aria_label: "Command",
                        placeholder: "npx",
                        value: "{form.command}",
                        oninput: move |e| edit(signal, |f| f.command = e.value()),
                    }
                }
                SettingRow { label: "Arguments", hint: "One to a line.{runs}",
                    textarea {
                        class: "settings-env mcp-wide",
                        aria_label: "Arguments",
                        placeholder: "-y\n@scope/server@1.2.3",
                        value: "{form.args}",
                        oninput: move |e| edit(signal, |f| f.args = e.value()),
                    }
                }
            }
            div { class: "settings-row mcp-lines-row",
                div { class: "settings-row-label",
                    "{what}"
                    div { class: "settings-hint",
                        "A secret is typed once and kept only by the work host; it is never shown again. Leave a secret empty to keep the one held."
                    }
                }
                div { class: "mcp-lines",
                    for (at, line) in form.lines().iter().enumerate() {
                        LineRow {
                            key: "{at}",
                            at,
                            line: line.clone(),
                            secret: form.secret_state(line),
                            how_choices: how_choices.clone(),
                        }
                    }
                    div {
                        Button {
                            onclick: move |_| edit(signal, |f| f.lines_mut().push(Line::new("", How::Plain, ""))),
                            if remote { "Add header" } else { "Add variable" }
                        }
                    }
                }
            }
            if state.scopes {
                SettingRow { label: "Scope", hint: "Selected bots only keeps it from every other session; turn it on in a bot's sheet.",
                    Select {
                        label: "Scope",
                        value: if form.scope == McpScope::Bots { "bots" } else { "all" },
                        choices: choices_of([("all", "All sessions"), ("bots", "Selected bots only")]),
                        onchange: move |key: String| edit(signal, |f| {
                            f.scope = if key == "bots" { McpScope::Bots } else { McpScope::All };
                        }),
                    }
                }
            }
            div { class: "settings-row",
                div { class: "settings-row-label",
                    "Given to"
                    div { class: "settings-hint",
                        "All of the agents that take servers unless you limit it. At least one stays."
                    }
                }
                div { class: "settings-row-control mcp-agents",
                    for agent in agents.clone() {
                        label { key: "{agent.key()}", class: "settings-confirm-choice",
                            input {
                                r#type: "checkbox",
                                checked: form.gives_to(agent),
                                onchange: {
                                    let all = agents.clone();
                                    move |e| edit(signal, |f| f.set_agent(agent, e.checked(), &all))
                                },
                            }
                            "{agent.label()}"
                        }
                    }
                }
            }
            if !problems.is_empty() || !warnings.is_empty() || !refused.is_empty() {
                div { class: "settings-row mcp-hints",
                    ul {
                        for text in refused {
                            li { key: "refused-{text}", class: "settings-error", "{text}" }
                        }
                        for text in problems.iter() {
                            li {
                                key: "{text}",
                                class: if attempted { "settings-error" } else { "settings-hint" },
                                "{text}"
                            }
                        }
                        for text in warnings {
                            li { key: "{text}", class: "settings-hint", "{text}" }
                        }
                    }
                }
            }
            div { class: "settings-row",
                div { class: "settings-row-label settings-hint",
                    "Saving writes the list on the work host at once. If the server is on, you are asked to confirm what it runs first."
                }
                div { class: "settings-row-control",
                    Button {
                        kind: "primary",
                        disabled: busy,
                        onclick: move |_| {
                            let Some(form) = state.form.peek().clone() else { return };
                            let mut attempted = state.attempted;
                            attempted.set(true);
                            if form.problems(&list).is_empty() {
                                state.save(Op::Upsert(Box::new(form.edit())), vec![]);
                            }
                        },
                        "Save"
                    }
                    Button {
                        disabled: busy,
                        onclick: move |_| {
                            let (mut form, mut attempted) = (state.form, state.attempted);
                            form.set(None);
                            attempted.set(false);
                        },
                        "Cancel"
                    }
                }
            }
        }
    }
}

/// A header or an environment variable of the form.
#[component]
fn LineRow(
    at: usize,
    line: Line,
    secret: SecretState,
    how_choices: Vec<crate::components::Choice>,
) -> Element {
    let state = use_context::<State>();
    let signal = state.form;
    let is_secret = line.how == How::Secret;
    let placeholder = match (line.how, secret) {
        (How::Secret, SecretState::Kept) => "set — leave empty to keep",
        (How::Secret, SecretState::Missing) => "not set",
        (How::Secret, SecretState::Given) => "",
        _ => "value",
    };
    let state_text = match (line.how, secret) {
        (How::Secret, SecretState::Kept) => "set",
        (How::Secret, SecretState::Missing) => "not set",
        (How::Secret, SecretState::Given) => "new value",
        _ => "",
    };
    rsx! {
        div { class: "mcp-line",
            input {
                class: "settings-command mcp-line-name",
                r#type: "text",
                aria_label: "Name",
                placeholder: "Name",
                value: "{line.name}",
                oninput: move |e| edit(signal, |f| {
                    if let Some(line) = f.lines_mut().get_mut(at) {
                        line.name = e.value();
                    }
                }),
            }
            Select {
                label: "How it is given",
                value: how_key(line.how),
                choices: how_choices,
                onchange: move |key: String| edit(signal, |f| {
                    if let Some(line) = f.lines_mut().get_mut(at) {
                        line.how = how_of(&key);
                        // A value typed for one way is not carried to another.
                        line.value.clear();
                    }
                }),
            }
            if line.how != How::Inherit {
                input {
                    class: "settings-command mcp-line-value",
                    r#type: if is_secret { "password" } else { "text" },
                    autocomplete: "off",
                    aria_label: if is_secret { "Secret value" } else { "Value" },
                    placeholder,
                    value: "{line.value}",
                    oninput: move |e| edit(signal, |f| {
                        if let Some(line) = f.lines_mut().get_mut(at) {
                            line.value = e.value();
                        }
                    }),
                }
            }
            if !state_text.is_empty() {
                span { class: if secret == SecretState::Missing { "login-standing missing" } else { "login-standing" }, "{state_text}" }
            }
            Button {
                title: "Remove",
                aria_label: "Remove",
                onclick: move |_| edit(signal, |f| {
                    if at < f.lines().len() {
                        f.lines_mut().remove(at);
                    }
                }),
                "Remove"
            }
        }
    }
}
