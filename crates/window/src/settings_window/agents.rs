//! The groups of options the Agents pages give each agent's new sessions.

use dioxus::prelude::*;
use tsumugi_model::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, OpenCodeOptions, PiOptions,
    PromptDelivery, SessionOptions, format_list, format_rules, parse_list, parse_rules,
};
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Agent, ProfileModels};

use super::Edits;
use crate::components::{
    EffortSelect, ModelPicker, Select, SettingGroup, SettingRow, TextArea, TextField, Toggle,
    choices_of, effort_choices, kept_effort, models_of,
};

/// The permission modes Claude Code takes, as it names them, with what the
/// Settings window calls each; empty leaves it to Claude Code.
const MODES: [(&str, &str); 5] = [
    ("", "Claude Code's own"),
    ("default", "Ask before acting"),
    ("acceptEdits", "Accept edits"),
    ("plan", "Plan only"),
    ("bypassPermissions", "Bypass permissions"),
];

/// The Model row of an agent's group: the models its profile lists, typed
/// in as `ModelPicker` takes them, any text being allowed since `--model`
/// takes more than a provider lists.
fn model_row(
    hint: &str,
    own: &str,
    value: String,
    models: Vec<tsumugi_model::ProviderModel>,
    onchange: impl FnMut(String) + 'static,
) -> Element {
    rsx! {
        SettingRow { label: "Model", hint: hint.to_string(),
            ModelPicker {
                class: "settings-command",
                aria_label: "Model",
                anything: true,
                default_label: own.to_string(),
                value,
                models,
                onchange,
            }
        }
    }
}

/// The effort row of an agent's group, called `label` there by the agent;
/// none for a model that takes no effort, with none chosen.
fn effort_row(
    label: &str,
    hint: &str,
    value: String,
    choices: Vec<crate::components::Choice>,
    onchange: impl FnMut(String) + 'static,
) -> Element {
    if choices.is_empty() && value.is_empty() {
        return rsx! {};
    }
    rsx! {
        SettingRow { label: label.to_string(), hint: hint.to_string(),
            EffortSelect {
                label: label.to_string(),
                class: "settings-command",
                value,
                choices,
                onchange,
            }
        }
    }
}

/// The edit that sets an agent's model to what was chosen and clears the
/// effort the model does not take, `model` and `effort` reaching those
/// fields of the options.
fn model_edit<T: 'static>(
    catalog: Vec<ProfileModels>,
    profile: ProfileId,
    agent: Agent,
    fields: fn(&mut T) -> (&mut String, &mut String),
) -> impl Fn(&mut T, String) + 'static {
    move |options, value: String| {
        let (model, effort) = fields(options);
        *model = value.trim().to_owned();
        *effort = kept_effort(&catalog, &profile, agent, model, effort);
    }
}

#[component]
pub(super) fn CodexGroup(
    title: String,
    options: CodexOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<CodexOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    let models = models_of(&catalog, &profile, Some(Agent::Codex)).to_vec();
    let efforts = effort_choices(&catalog, &profile, Agent::Codex, &options.model);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "Empty to use Codex's own model.",
                "Codex's own",
                options.model.clone(),
                models,
                edits.of(model_edit(catalog, profile, Agent::Codex, |o: &mut CodexOptions| (&mut o.model, &mut o.reasoning_effort))),
            )}
            {effort_row(
                "Reasoning effort",
                "A level the selected model supports, or Default for Codex's own.",
                options.reasoning_effort.clone(),
                efforts,
                edits.of(|o, value: String| o.reasoning_effort = value),
            )}
            SettingRow { label: "Approval policy", hint: "When Codex asks before running a command. Never ask keeps sandbox restrictions in place.",
                Select { label: "Approval policy", value: options.approval_policy,
                    choices: choices_of([("", "Codex's own"), ("on-request", "Ask when needed"), ("never", "Never ask")]),
                    onchange: edits.of(|o, value: String| o.approval_policy = value),
                }
            }
            SettingRow { label: "Sandbox", hint: "Where commands can write. Full access removes the sandbox.",
                Select { label: "Sandbox", value: options.sandbox_mode,
                    choices: choices_of([("", "Codex's own"), ("read-only", "Read only"), ("workspace-write", "Workspace write"), ("danger-full-access", "Full access")]),
                    onchange: edits.of(|o, value: String| o.sandbox_mode = value),
                }
            }
        }
    }
}

/// How Pi sessions run: their model, thinking level and the tools they are
/// given, which is all Pi has for permissions.
#[component]
pub(super) fn PiGroup(
    title: String,
    options: PiOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<PiOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    let models = models_of(&catalog, &profile, Some(Agent::Pi)).to_vec();
    let efforts = effort_choices(&catalog, &profile, Agent::Pi, &options.model);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "As provider/id, the way Pi's --model takes it; empty for Pi's own.",
                "Pi's own",
                options.model.clone(),
                models,
                edits.of(model_edit(catalog, profile, Agent::Pi, |o: &mut PiOptions| (&mut o.model, &mut o.thinking))),
            )}
            {effort_row(
                "Thinking",
                "A level the selected model supports, or Default for Pi's own.",
                options.thinking.clone(),
                efforts,
                edits.of(|o, value: String| o.thinking = value),
            )}
            SettingRow { label: "Tools", hint: "The tools they may use, separated by commas; empty for Pi's own set. Pi asks before no tool call and has no sandbox: a session given bash runs any command.",
                TextField {
                    value: "{format_list(&options.tools)}",
                    aria_label: "Tools",
                    placeholder: "read, bash, edit, write",
                    onchange: edits.of(|o, value: String| o.tools = parse_list(&value)),
                }
            }
        }
    }
}

/// How Cursor CLI sessions run: their model, the mode they start in and
/// whether they run in Cursor's sandbox.
#[component]
pub(super) fn CursorGroup(
    title: String,
    options: CursorOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<CursorOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "As `agent models` lists it; empty for Cursor's own.",
                "Cursor's own",
                options.model.clone(),
                models_of(&catalog, &profile, Some(Agent::Cursor)).to_vec(),
                edits.of(|o, value: String| o.model = value.trim().into()),
            )}
            SettingRow { label: "Mode", hint: "`plan` plans without editing, `ask` answers without editing; empty for Cursor's agent mode.",
                TextField {
                    list: "cursor-modes",
                    aria_label: "Mode",
                    value: options.mode,
                    placeholder: "agent",
                    onchange: edits.of(|o, value: String| o.mode = value.trim().into()),
                }
                datalist { id: "cursor-modes",
                    for value in ["plan", "ask"] {
                        option { key: "{value}", value: value }
                    }
                }
            }
            SettingRow { label: "Sandbox", hint: "`enabled` or `disabled`; empty for the sandbox setting Cursor keeps.",
                TextField {
                    list: "cursor-sandbox",
                    aria_label: "Sandbox",
                    value: options.sandbox,
                    placeholder: "Cursor's own",
                    onchange: edits.of(|o, value: String| o.sandbox = value.trim().into()),
                }
                datalist { id: "cursor-sandbox",
                    for value in ["enabled", "disabled"] {
                        option { key: "{value}", value: value }
                    }
                }
            }
        }
    }
}

/// How Antigravity sessions run: their model, reasoning effort, execution mode
/// and whether the terminal sandbox is enabled.
#[component]
pub(super) fn AntigravityGroup(
    title: String,
    options: AntigravityOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<AntigravityOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    let models = models_of(&catalog, &profile, Some(Agent::Antigravity)).to_vec();
    let efforts = effort_choices(&catalog, &profile, Agent::Antigravity, &options.model);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "As `agy models` lists it; empty for Antigravity's own.",
                "Antigravity's own",
                options.model.clone(),
                models,
                edits.of(model_edit(catalog, profile, Agent::Antigravity, |o: &mut AntigravityOptions| (&mut o.model, &mut o.effort))),
            )}
            {effort_row(
                "Reasoning effort",
                "A level the selected model supports, or Default for Antigravity's own.",
                options.effort.clone(),
                efforts,
                edits.of(|o, value: String| o.effort = value),
            )}
            SettingRow { label: "Mode", hint: "`accept-edits`, `auto` or `plan`; empty for Antigravity's own.",
                TextField {
                    list: "antigravity-modes",
                    aria_label: "Mode",
                    value: options.mode,
                    placeholder: "Antigravity's own",
                    onchange: edits.of(|o, value: String| o.mode = value.trim().into()),
                }
                datalist { id: "antigravity-modes",
                    for value in ["accept-edits", "auto", "plan"] {
                        option { key: "{value}", value: value }
                    }
                }
            }
            SettingRow { label: "Sandbox", hint: "Run with terminal restrictions enabled (`--sandbox`).",
                Toggle {
                    checked: options.sandbox,
                    onchange: edits.of(|o, on: bool| o.sandbox = on),
                }
            }
        }
    }
}

/// How a command agent's first prompt reaches its program; the program
/// itself is the launch command below.
#[component]
pub(super) fn GenericGroup(
    title: String,
    options: GenericOptions,
    set: Callback<GenericOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    let delivery = match options.prompt {
        PromptDelivery::Argv => "argv",
        PromptDelivery::Separated => "separated",
        PromptDelivery::Flag => "flag",
        PromptDelivery::Typed => "typed",
    };
    rsx! {
        SettingGroup { title: "{title}",
            SettingRow { label: "First prompt", hint: "How the first prompt reaches the program: as its last argument, after `--`, after a flag, or not at all.",
                Select { label: "First prompt", value: delivery,
                    choices: choices_of([("argv", "Last argument"), ("separated", "After --"), ("flag", "After a flag"), ("typed", "Not sent")]),
                    onchange: edits.of(|o, value: String| {
                        o.prompt = match value.as_str() {
                            "separated" => PromptDelivery::Separated,
                            "flag" => PromptDelivery::Flag,
                            "typed" => PromptDelivery::Typed,
                            _ => PromptDelivery::Argv,
                        }
                    }),
                }
            }
            if options.prompt == PromptDelivery::Flag {
                SettingRow { label: "Prompt flag", hint: "The flag that takes the prompt.",
                    TextField {
                        value: options.prompt_flag,
                        aria_label: "Prompt flag",
                        placeholder: "-i",
                        onchange: edits.of(|o, value: String| o.prompt_flag = value.trim().into()),
                    }
                }
            }
        }
    }
}

/// How OpenCode sessions run: their model, the agent they start as, their
/// permission rules and whether they approve on their own, which is all
/// OpenCode has for permissions.
#[component]
pub(super) fn OpenCodeGroup(
    title: String,
    options: OpenCodeOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<OpenCodeOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "As provider/model, the way OpenCode lists its models; empty for OpenCode's own.",
                "OpenCode's own",
                options.model.clone(),
                models_of(&catalog, &profile, Some(Agent::OpenCode)).to_vec(),
                edits.of(|o, value: String| o.model = value.trim().into()),
            )}
            SettingRow { label: "Agent", hint: "The primary agent they start as, one of OpenCode's or its login's own; empty for OpenCode's default.",
                TextField {
                    list: "opencode-agents",
                    aria_label: "Agent",
                    value: options.agent,
                    placeholder: "build",
                    onchange: edits.of(|o, value: String| o.agent = value.trim().into()),
                }
                datalist { id: "opencode-agents",
                    for value in ["build", "plan"] {
                        option { key: "{value}", value: value }
                    }
                }
            }
            SettingRow { label: "Permission rules", hint: "One a line: allow, ask or deny, then what a tool does, such as edit, shell or webfetch, then what it is done to, * for anything. They come after its login's own, and the last that matches a tool call decides. OpenCode has no sandbox: a session allowed shell runs any command.",
                TextArea {
                    value: "{format_rules(&options.permissions)}",
                    placeholder: "ask shell *",
                    onchange: edits.of(|o, value: String| o.permissions = parse_rules(&value)),
                }
            }
            SettingRow { label: "Approve on their own", hint: "Every tool call no rule denies runs without asking, as OpenCode's --auto does.",
                Toggle {
                    checked: options.auto,
                    onchange: edits.of(|o, on: bool| o.auto = on),
                }
            }
        }
    }
}

/// How sessions of one kind run: their model, permission mode, the tools
/// denied them, and whether Tsumugi's channel warning is confirmed for them.
#[component]
pub(super) fn SessionGroup(
    title: String,
    options: SessionOptions,
    profile: ProfileId,
    catalog: Vec<ProfileModels>,
    set: Callback<SessionOptions>,
) -> Element {
    let edits = Edits::new(&options, set);
    let models = models_of(&catalog, &profile, Some(Agent::Claude)).to_vec();
    let efforts = effort_choices(&catalog, &profile, Agent::Claude, &options.model);
    rsx! {
        SettingGroup { title: "{title}",
            {model_row(
                "The model they start with, as Claude Code's --model takes it; empty for Claude Code's own.",
                "Claude Code's own",
                options.model.clone(),
                models,
                edits.of(model_edit(catalog, profile, Agent::Claude, |o: &mut SessionOptions| (&mut o.model, &mut o.effort))),
            )}
            {effort_row(
                "Reasoning effort",
                "A level the selected model supports, or Default for Claude Code's own.",
                options.effort.clone(),
                efforts,
                edits.of(|o, value: String| o.effort = value),
            )}
            SettingRow { label: "Permission mode", hint: "How they ask before they act.",
                Select { label: "Permission mode", value: options.permission_mode,
                    choices: choices_of(MODES),
                    onchange: edits.of(|o, value: String| o.permission_mode = value),
                }
            }
            SettingRow { label: "Tools denied", hint: "Tools they may not use, separated by commas.",
                TextField {
                    value: "{format_list(&options.disallowed_tools)}",
                    placeholder: "Edit, Write",
                    onchange: edits.of(|o, value: String| o.disallowed_tools = parse_list(&value)),
                }
            }
            SettingRow { label: "Confirm Tsumugi's channel warning", hint: "Confirm, once a launch, Claude Code's warning about loading development channels when it names Tsumugi's own channel alone; every other dialog stays yours.",
                Toggle {
                    checked: options.confirm_channel_warning,
                    onchange: edits.of(|o, on: bool| o.confirm_channel_warning = on),
                }
            }
        }
    }
}
