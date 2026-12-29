//! The options each agent's profile gives its new sessions.
use super::{profiles::edit, widgets::Cx};
use eframe::egui::Ui;
use tsumugi_model::{
    Agent, ProfileModels,
    config::{PromptDelivery, format_list, format_rules, parse_list, parse_rules},
    profile::{AgentOptions, AgentProfile},
};
use tsumugi_window_shared::launch::{effort_choices, kept_effort, models_of};

/// The permission modes Claude Code takes, as it names them, with what each
/// is called here; empty leaves it to Claude Code.
const MODES: [(&str, &str); 5] = [
    ("", "Claude Code's own"),
    ("default", "Ask before acting"),
    ("acceptEdits", "Accept edits"),
    ("plan", "Plan only"),
    ("bypassPermissions", "Bypass permissions"),
];

/// A setter of one field of the profile's options of the kind `$kind`.
macro_rules! set {
    ($profile:expr, $kind:ident, |$o:ident, $v:ident: $t:ty| $body:expr) => {{
        let id = $profile.id.clone();
        move |s: &mut tsumugi_core::settings::Settings, $v: $t| {
            edit(s, &id, |p| {
                if let AgentOptions::$kind($o) = &mut p.options {
                    $body;
                }
            })
        }
    }};
}

fn named<const N: usize>(choices: [(&str, &str); N]) -> [(String, String); N] {
    choices.map(|(value, name)| (value.to_string(), name.to_string()))
}

/// The model row, and the effort row for a model that takes one. A model
/// chosen clears the effort it does not take.
macro_rules! model_and_effort {
    ($ui:ident, $cx:ident, $catalog:ident, $profile:ident, $agent:ident, $kind:ident,
     $options:ident . $effort:ident, $says:expr, $own:expr, $label:expr, $effort_says:expr) => {{
        let models = models_of($catalog, &$profile.id, Some(Agent::$agent));
        let catalog = $catalog.to_vec();
        let id = $profile.id.clone();
        $cx.model(
            $ui,
            "Model",
            $says,
            $own,
            &$options.model,
            models,
            set!($profile, $kind, |o, v: String| {
                o.model = v.trim().to_owned();
                o.$effort = kept_effort(&catalog, &id, Agent::$agent, &o.model, &o.$effort);
            }),
        );
        let efforts = effort_choices($catalog, &$profile.id, Agent::$agent, &$options.model);
        if !efforts.is_empty() {
            $cx.choice(
                $ui,
                $label,
                $effort_says,
                $options.$effort.clone(),
                efforts,
                set!($profile, $kind, |o, v: String| o.$effort = v),
            );
        }
    }};
}

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, catalog: &[ProfileModels], profile: &AgentProfile) {
    match &profile.options {
        AgentOptions::Claude(options) => {
            model_and_effort!(
                ui,
                cx,
                catalog,
                profile,
                Claude,
                Claude,
                options.effort,
                "The model they start with, as Claude Code's --model takes it; empty for Claude Code's own.",
                "Claude Code's own",
                "Reasoning effort",
                "A level the selected model supports, or Default for Claude Code's own."
            );
            cx.choice(
                ui,
                "Permission mode",
                "How they ask before they act.",
                options.permission_mode.clone(),
                named(MODES),
                set!(profile, Claude, |o, v: String| o.permission_mode = v),
            );
            cx.text(
                ui,
                "Tools denied",
                "Tools they may not use, separated by commas.",
                &format_list(&options.disallowed_tools),
                1,
                "Edit, Write",
                set!(profile, Claude, |o, v: &str| o.disallowed_tools =
                    parse_list(v)),
            );
            cx.toggle(
                ui,
                "Confirm Tsumugi's channel warning",
                "Confirm, once a launch, Claude Code's warning about loading development channels when it names Tsumugi's own channel alone; every other dialog stays yours.",
                options.confirm_channel_warning,
                set!(profile, Claude, |o, v: bool| o.confirm_channel_warning = v),
            );
        }
        AgentOptions::Codex(options) => {
            model_and_effort!(
                ui,
                cx,
                catalog,
                profile,
                Codex,
                Codex,
                options.reasoning_effort,
                "Empty to use Codex's own model.",
                "Codex's own",
                "Reasoning effort",
                "A level the selected model supports, or Default for Codex's own."
            );
            cx.choice(
                ui,
                "Approval policy",
                "When Codex asks before running a command. Never ask keeps sandbox restrictions in place.",
                options.approval_policy.clone(),
                named([
                    ("", "Codex's own"),
                    ("on-request", "Ask when needed"),
                    ("never", "Never ask"),
                ]),
                set!(profile, Codex, |o, v: String| o.approval_policy = v),
            );
            cx.choice(
                ui,
                "Sandbox",
                "Where commands can write. Full access removes the sandbox.",
                options.sandbox_mode.clone(),
                named([
                    ("", "Codex's own"),
                    ("read-only", "Read only"),
                    ("workspace-write", "Workspace write"),
                    ("danger-full-access", "Full access"),
                ]),
                set!(profile, Codex, |o, v: String| o.sandbox_mode = v),
            );
        }
        AgentOptions::Pi(options) => {
            model_and_effort!(
                ui,
                cx,
                catalog,
                profile,
                Pi,
                Pi,
                options.thinking,
                "As provider/id, the way Pi's --model takes it; empty for Pi's own.",
                "Pi's own",
                "Thinking",
                "A level the selected model supports, or Default for Pi's own."
            );
            cx.text(
                ui,
                "Tools",
                "The tools they may use, separated by commas; empty for Pi's own set. Pi asks before no tool call and has no sandbox: a session given bash runs any command.",
                &format_list(&options.tools),
                1,
                "read, bash, edit, write",
                set!(profile, Pi, |o, v: &str| o.tools = parse_list(v)),
            );
        }
        AgentOptions::Cursor(options) => {
            cx.model(
                ui,
                "Model",
                "As `agent models` lists it; empty for Cursor's own.",
                "Cursor's own",
                &options.model,
                models_of(catalog, &profile.id, Some(Agent::Cursor)),
                set!(profile, Cursor, |o, v: String| o.model = v.trim().into()),
            );
            cx.text(
                ui,
                "Mode",
                "`plan` plans without editing, `ask` answers without editing; empty for Cursor's agent mode.",
                &options.mode,
                1,
                "agent",
                set!(profile, Cursor, |o, v: &str| o.mode = v.trim().into()),
            );
            cx.text(
                ui,
                "Sandbox",
                "`enabled` or `disabled`; empty for the sandbox setting Cursor keeps.",
                &options.sandbox,
                1,
                "Cursor's own",
                set!(profile, Cursor, |o, v: &str| o.sandbox = v.trim().into()),
            );
        }
        AgentOptions::Antigravity(options) => {
            model_and_effort!(
                ui,
                cx,
                catalog,
                profile,
                Antigravity,
                Antigravity,
                options.effort,
                "As `agy models` lists it; empty for Antigravity's own.",
                "Antigravity's own",
                "Reasoning effort",
                "A level the selected model supports, or Default for Antigravity's own."
            );
            cx.text(
                ui,
                "Mode",
                "`accept-edits`, `auto` or `plan`; empty for Antigravity's own.",
                &options.mode,
                1,
                "Antigravity's own",
                set!(profile, Antigravity, |o, v: &str| o.mode = v.trim().into()),
            );
            cx.toggle(
                ui,
                "Sandbox",
                "Run with terminal restrictions enabled (`--sandbox`).",
                options.sandbox,
                set!(profile, Antigravity, |o, v: bool| o.sandbox = v),
            );
        }
        AgentOptions::OpenCode(options) => {
            cx.model(
                ui,
                "Model",
                "As provider/model, the way OpenCode lists its models; empty for OpenCode's own.",
                "OpenCode's own",
                &options.model,
                models_of(catalog, &profile.id, Some(Agent::OpenCode)),
                set!(profile, OpenCode, |o, v: String| o.model = v.trim().into()),
            );
            cx.text(
                ui,
                "Agent",
                "The primary agent they start as, one of OpenCode's or its login's own; empty for OpenCode's default.",
                &options.agent,
                1,
                "build",
                set!(profile, OpenCode, |o, v: &str| o.agent = v.trim().into()),
            );
            cx.text(
                ui,
                "Permission rules",
                "One a line: allow, ask or deny, then what a tool does, such as edit, shell or webfetch, then what it is done to, * for anything. They come after its login's own, and the last that matches a tool call decides. OpenCode has no sandbox: a session allowed shell runs any command.",
                &format_rules(&options.permissions),
                3,
                "ask shell *",
                set!(profile, OpenCode, |o, v: &str| o.permissions = parse_rules(v)),
            );
            cx.toggle(
                ui,
                "Approve on their own",
                "Every tool call no rule denies runs without asking, as OpenCode's --auto does.",
                options.auto,
                set!(profile, OpenCode, |o, v: bool| o.auto = v),
            );
        }
        AgentOptions::Generic(options) => {
            cx.choice(
                ui,
                "First prompt",
                "How the first prompt reaches the program: as its last argument, after `--`, after a flag, or not at all.",
                options.prompt,
                [
                    (PromptDelivery::Argv, "Last argument"),
                    (PromptDelivery::Separated, "After --"),
                    (PromptDelivery::Flag, "After a flag"),
                    (PromptDelivery::Typed, "Not sent"),
                ]
                .map(|(v, name)| (v, name.to_string())),
                set!(profile, Generic, |o, v: PromptDelivery| o.prompt = v),
            );
            if options.prompt == PromptDelivery::Flag {
                cx.text(
                    ui,
                    "Prompt flag",
                    "The flag that takes the prompt.",
                    &options.prompt_flag,
                    1,
                    "-i",
                    set!(profile, Generic, |o, v: &str| o.prompt_flag =
                        v.trim().into()),
                );
            }
        }
    }
}
