//! Google Antigravity CLI (`agy`): started in its own terminal interface,
//! asked for its available models, quota usage and login standing, and read
//! back from the transcripts, metadata and prompt history it keeps under
//! `~/.gemini/antigravity-cli/`.

use std::time::Duration;

use tsumugi_model::profile::LoginStanding;

use super::*;

mod commands;
mod history;
mod mcp;
mod models;
mod past;
pub mod plugin;
mod send;

pub use send::{ADDRESS, CSRF, Endpoint};
#[cfg(test)]
mod child_tests;
mod subagents;
mod transcript;
mod trusted;
mod usage;

pub(crate) use trusted::trust;

/// Where Antigravity CLI keeps its conversations, transcripts and prompt
/// history under `home`. `agy` takes no environment variable to relocate it.
fn root(home: &Path) -> PathBuf {
    home.join(".gemini").join("antigravity-cli")
}

/// The alternate binding reverses the configured action of Enter.
pub fn steer_key(home: &Path) -> Option<tsumugi_model::Key> {
    use tsumugi_model::Key;
    let settings = match std::fs::read(root(home).join("settings.json")) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(_) => return None,
    };
    match settings.get("queuedMessages") {
        None => Some(Key::new("m").alt()),
        Some(value) if value == "queue" => Some(Key::new("m").alt()),
        Some(value) if value == "sendImmediately" => Some(Key::new("Enter")),
        _ => None,
    }
}

pub struct Antigravity;

impl Antigravity {
    /// Hand `text` to `conversation`, an idle one, through the API of the
    /// language server at `endpoint`, as `context` starts `agy`.
    pub fn send(
        context: &AgentContext,
        cwd: PathBuf,
        endpoint: &Endpoint,
        conversation: &str,
        text: &str,
    ) -> DeliveryFuture {
        let started = Self.launch(
            context,
            send::args(conversation, text),
            send::environment(endpoint),
        );
        Box::pin(send::run(started, cwd, send::TIMEOUT))
    }
}

impl AgentAdapter for Antigravity {
    fn agent(&self) -> Agent {
        Agent::Antigravity
    }

    // `agy` takes no flag to append a system prompt, so Tsumugi's instructions
    // are not passed on the command line.
    fn instruction_args(&self, _instructions: &str, _state: &Path) -> Vec<String> {
        Vec::new()
    }

    // `agy` reads files referenced with `@` in the prompt; it takes no pasted
    // image paths separately.
    fn image_prompt(&self, text: &str, images: &[PathBuf]) -> String {
        let mut prompt = text.to_string();
        for image in images {
            if !prompt.is_empty() {
                prompt.push(' ');
            }
            prompt.push_str(&format!("@{}", image.display()));
        }
        prompt
    }

    fn program(&self) -> String {
        "agy".into()
    }

    fn state_variable(&self) -> &'static str {
        ""
    }

    fn denies(&self, _name: &str) -> bool {
        false
    }

    fn login_args(&self) -> Vec<String> {
        vec!["login".into()]
    }

    fn status_args(&self, _context: &AgentContext) -> Vec<String> {
        vec!["login".into(), "--status".into()]
    }

    fn standing(&self, code: Option<i32>, _out: &str) -> LoginStanding {
        crate::login::by_status(code)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            command_probe: true,
            usage_limits: true,
            shell_bang: true,
        }
    }

    fn builtin_commands(&self) -> Vec<crate::commands::Command> {
        commands::builtins()
    }

    fn commands(&self, context: AgentContext, dir: PathBuf) -> Probe<crate::commands::Command> {
        Box::pin(async move {
            let home = context.variable("HOME");
            tokio::task::spawn_blocking(move || commands::found(&dir, home.as_deref()))
                .await
                .ok()
        })
    }

    fn models_within(
        &self,
        context: AgentContext,
        dir: PathBuf,
        timeout: Duration,
    ) -> Probe<tsumugi_model::ProviderModel> {
        let start = self.launch(&context, vec!["models".into()], Vec::new());
        Box::pin(async move { models::probe(start, &dir, timeout).await })
    }

    fn usage_windows(&self, model: &str) -> (crate::usage::Window, crate::usage::Window) {
        usage::windows(model)
    }

    fn usage(&self, context: AgentContext, home: PathBuf) -> Probe<crate::usage::Limit> {
        let start = self.launch(&context, vec!["usage".into(), "--json".into()], Vec::new());
        Box::pin(async move { usage::probe(start, &home, crate::usage::PROBE_TIMEOUT).await })
    }

    fn resume_args(&self, context: &AgentContext, conversation: &str) -> Option<Vec<String>> {
        let mut args = options(context);
        args.extend(["--resume".into(), conversation.into()]);
        Some(args)
    }

    fn past(
        &self,
        context: &AgentContext,
        home: &Path,
        dir: Option<&Path>,
    ) -> Vec<tsumugi_model::Past> {
        crate::kept_in(context, past::read(&root(home), dir))
    }

    fn discover_conversation(
        &self,
        _context: AgentContext,
        home: PathBuf,
        cwd: PathBuf,
        since_ms: u64,
        taken: Vec<String>,
    ) -> ConversationLookup {
        let root = root(&home);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || past::begun(&root, &cwd, since_ms, &taken))
                .await
                .ok()
                .flatten()
        })
    }

    fn work_behind(
        &self,
        _context: &AgentContext,
        home: &Path,
        session: &tsumugi_model::Session,
    ) -> Option<Box<dyn crate::WorkBehind>> {
        if session.rest.is_some() || session.session_id.is_empty() {
            return None;
        }
        Some(Box::new(subagents::Behind::new(
            root(home),
            session.session_id.clone(),
        )))
    }

    fn transcript(
        &self,
        _context: &AgentContext,
        home: &Path,
        session: &tsumugi_model::Session,
    ) -> Option<Box<dyn ConversationReader>> {
        if session.session_id.is_empty() {
            return None;
        }
        Some(Box::new(transcript::Transcript::open(
            root(home),
            session.session_id.clone(),
            session.started_dir(),
            home,
        )))
    }

    fn preview(&self, past: &tsumugi_model::Past) -> Option<tsumugi_model::Preview> {
        past::preview(past.log.as_deref()?)
    }

    fn search(
        &self,
        past: &tsumugi_model::Past,
        words: &crate::Words,
    ) -> Option<(tsumugi_model::Turn, usize)> {
        crate::search::read(past.log.as_deref()?, words, past::turn)
    }

    fn history(&self, _context: &AgentContext, home: &Path, project: &Path) -> Vec<String> {
        history::read(&root(home), project)
    }

    fn start_args(
        &self,
        context: &AgentContext,
        _name: &str,
        _conversation: &str,
        prompt: &str,
    ) -> Vec<String> {
        let mut args = options(context);
        if !prompt.is_empty() {
            args.extend(["--prompt-interactive".into(), prompt.into()]);
        }
        args
    }

    fn rename_command(&self, name: &str) -> Option<String> {
        let name = name.trim();
        (!name.is_empty()).then(|| format!("/rename {name}"))
    }
}

/// How a session runs, as `context` says.
fn options(context: &AgentContext) -> Vec<String> {
    let options = context.antigravity();
    let effort = if tsumugi_model::model_fixes_effort(Agent::Antigravity, &options.model) {
        ""
    } else {
        options.effort.as_str()
    };
    // The language server starts the plugin with its own environment. A
    // shared one could give this session another session’s credentials.
    let mut args = vec!["--no-server".into()];
    for (flag, value) in [
        ("--model", options.model.as_str()),
        ("--effort", effort),
        ("--mode", options.mode.as_str()),
    ] {
        if !value.trim().is_empty() {
            args.extend([flag.into(), value.trim().into()]);
        }
    }
    if options.sandbox {
        args.push("--sandbox".into());
    }
    args
}

/// A session kept from changing anything: plan mode with sandbox enabled.
pub fn read_only(context: &mut AgentContext) {
    if let Some(options) = context.antigravity_mut() {
        options.mode = "plan".into();
        options.sandbox = true;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn antigravity_steers_with_the_alternate_key_by_default() {
        use tsumugi_model::Key;
        let home = tempfile::tempdir().unwrap();
        let dir = root(home.path());
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(steer_key(home.path()), Some(Key::new("m").alt()));
        for (settings, key) in [
            ("{", Some(Key::new("m").alt())),
            ("{}", Some(Key::new("m").alt())),
            (r#"{"queuedMessages":"queue"}"#, Some(Key::new("m").alt())),
            (
                r#"{"queuedMessages":"sendImmediately"}"#,
                Some(Key::new("Enter")),
            ),
            (r#"{"queuedMessages":"other"}"#, None),
        ] {
            std::fs::write(dir.join("settings.json"), settings).unwrap();
            assert_eq!(steer_key(home.path()), key);
        }
    }

    use super::*;
    use tsumugi_model::config::AntigravityOptions;
    use tsumugi_model::profile::AgentOptions;

    fn with(options: AntigravityOptions) -> AgentContext {
        AgentContext {
            options: AgentOptions::Antigravity(options),
            ..AgentContext::builtin(Agent::Antigravity)
        }
    }

    #[test]
    fn a_session_starts_agy_with_prompt_interactive_when_a_prompt_is_given() {
        let context = AgentContext::builtin(Agent::Antigravity);
        assert_eq!(
            Antigravity.start_args(&context, "fix", "", "read"),
            ["--no-server", "--prompt-interactive", "read"]
        );
        assert_eq!(
            Antigravity.start_args(&context, "fix", "", ""),
            ["--no-server"]
        );
        assert!(Antigravity.conversation().is_empty());
        assert_eq!(Antigravity.program(), "agy");
    }

    #[test]
    fn a_profile_s_model_effort_mode_and_sandbox_are_agy_s_own_flags() {
        let context = with(AntigravityOptions {
            model: " gemini-4-neon ".into(),
            effort: "high".into(),
            mode: "accept-edits".into(),
            sandbox: true,
        });
        assert_eq!(
            Antigravity.start_args(&context, "", "", "--help"),
            [
                "--no-server",
                "--model",
                "gemini-4-neon",
                "--effort",
                "high",
                "--mode",
                "accept-edits",
                "--sandbox",
                "--prompt-interactive",
                "--help"
            ]
        );
    }

    #[test]
    fn a_model_with_a_fixed_effort_overrides_a_saved_effort() {
        let context = with(AntigravityOptions {
            model: " gemini-4-neon-high ".into(),
            effort: "xhigh".into(),
            ..Default::default()
        });
        assert_eq!(
            Antigravity.start_args(&context, "", "", ""),
            ["--no-server", "--model", "gemini-4-neon-high"]
        );
    }

    #[test]
    fn a_conversation_resumes_by_its_id_with_profile_options() {
        let context = with(AntigravityOptions {
            model: "gemini-4-neon-high".into(),
            ..AntigravityOptions::default()
        });
        assert_eq!(
            Antigravity.resume_args(&context, "c0ffee").unwrap(),
            [
                "--no-server",
                "--model",
                "gemini-4-neon-high",
                "--resume",
                "c0ffee"
            ]
        );
    }

    #[test]
    fn a_read_only_session_runs_in_plan_mode_and_sandbox() {
        let mut context = with(AntigravityOptions {
            mode: "auto".into(),
            sandbox: false,
            ..AntigravityOptions::default()
        });
        read_only(&mut context);
        assert_eq!(
            Antigravity.start_args(&context, "", "", ""),
            ["--no-server", "--mode", "plan", "--sandbox"]
        );
    }

    #[test]
    fn images_are_named_in_the_prompt_by_path() {
        let images = [PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.png")];
        assert_eq!(
            Antigravity.image_prompt("look", &images),
            "look @/tmp/a.png @/tmp/b.png"
        );
        assert_eq!(
            Antigravity.image_prompt("", &images),
            "@/tmp/a.png @/tmp/b.png"
        );
        assert!(Antigravity.image_pastes(&images).is_empty());
    }

    #[test]
    fn standing_distinguishes_logged_in_logged_out_missing_and_unknown() {
        assert_eq!(Antigravity.standing(Some(0), ""), LoginStanding::LoggedIn);
        assert_eq!(Antigravity.standing(Some(1), ""), LoginStanding::LoggedOut);
        assert_eq!(Antigravity.standing(Some(127), ""), LoginStanding::Missing);
        assert_eq!(
            Antigravity.standing(Some(2), "unexpected failure"),
            LoginStanding::Unknown
        );
    }

    #[test]
    fn the_screen_tells_whether_antigravity_works_asks_or_waits_at_its_input() {
        use crate::testing::screen;
        use tsumugi_model::{StartupReadiness, State, Wait};
        for (shown, state) in [
            ("Thinking... (esc to interrupt)", Some(State::Working)),
            ("❯ Type a message\n/ for commands", Some(State::Idle)),
            (
                "Run command?\nAllow once  Always allow  Deny",
                Some(State::Waiting(Wait::Permission)),
            ),
            (
                "Select a model\nEnter to select · Esc to cancel",
                Some(State::Waiting(Wait::Input)),
            ),
            ("Loading Antigravity...", None),
        ] {
            assert_eq!(Antigravity.screen_state(&screen(shown)), state, "{shown:?}");
        }
        assert_eq!(
            Antigravity.startup_readiness(&screen("❯ Type a message")),
            Some(StartupReadiness::Ready)
        );
        assert!(Antigravity.dialog_open(&screen("Enter to select · Esc to cancel")));
        assert!(!Antigravity.dialog_open(&screen("Thinking... (esc to interrupt)")));
        assert!(!Antigravity.dialog_open(&screen("❯ Type a message")));
    }

    #[test]
    fn the_footer_hint_while_a_turn_runs_is_work_and_not_a_dialog() {
        use crate::testing::screen;
        use tsumugi_model::{State, Wait};
        let gap = " ".repeat(40);
        let working = format!(
            "● Reading files\n────\n>\n────\nesc to cancel{gap}auto · Gemini 4 Neon · high"
        );
        let idle = format!("────\n>\n────\n? for shortcuts{gap}auto · Gemini 4 Neon · high");
        let picker = "Select a model\nEnter to select · Esc to cancel";
        assert!(!Antigravity.dialog_open(&screen(&working)));
        assert_eq!(
            Antigravity.screen_state(&screen(&working)),
            Some(State::Working)
        );
        assert!(!Antigravity.dialog_open(&screen(&idle)));
        assert_eq!(Antigravity.screen_state(&screen(&idle)), Some(State::Idle));
        // The picker also says "Esc to cancel", but it is a dialog first.
        assert!(Antigravity.dialog_open(&screen(picker)));
        assert_eq!(
            Antigravity.screen_state(&screen(picker)),
            Some(State::Waiting(Wait::Input))
        );
    }

    #[test]
    fn the_footer_s_count_of_tasks_tells_a_command_running_behind_the_turn() {
        use crate::testing::screen;
        use tsumugi_model::State;
        let rule = "─".repeat(120);
        let gap = " ".repeat(60);
        // As agy 1.6.4 draws it: the commands listed between the input box and the footer.
        let shown = |said: &str, listed: &str, footer: &str| {
            screen(&format!(
                "● Running (sleep 150) (ctrl+o to expand)\n\n  {said}\n\n{rule}\n> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)\n{rule}\n{listed}{footer}"
            ))
        };
        let listed = format!("  ● [08:21:42] sleep 150 running\n{rule}\n");
        let tasks = "auto · Gemini Neon · low · 1 task(s) · /tasks";
        let behind = shown("started", &listed, &format!("? for shortcuts{gap}{tasks}"));
        assert_eq!(Antigravity.screen_state(&behind), Some(State::Background));
        assert!(!Antigravity.dialog_open(&behind));

        let working = shown("started", &listed, &format!("esc to cancel{gap}{tasks}"));
        assert_eq!(Antigravity.screen_state(&working), Some(State::Working));

        let ended = shown(
            tasks,
            "",
            &format!("? for shortcuts{gap}auto · Gemini Neon · low"),
        );
        assert_eq!(Antigravity.screen_state(&ended), Some(State::Idle));
    }

    #[test]
    fn a_question_dialog_is_a_dialog_though_the_footer_says_esc_to_cancel() {
        use crate::testing::screen;
        use tsumugi_model::{State, Wait};
        let gap = " ".repeat(40);
        let footer = format!("esc to cancel{gap}auto · Gemini 4 Hydrogen · low");
        for hint in [
            "↑/↓ Navigate · enter Select · esc Skip",
            "↑/↓ Navigate · → Next · space Toggle · enter Submit · esc Skip",
            "↑/↓ Navigate · ← Back · enter Submit All · esc Skip",
            "enter Submit · esc Back",
        ] {
            let shown = format!(
                "Question 1/1: Pick a colour\n\n> 1. Red\n  2. Green\n  3. Write-in...\n\n  {hint}\n{footer}"
            );
            assert!(Antigravity.dialog_open(&screen(&shown)), "{hint}");
            assert_eq!(
                Antigravity.screen_state(&screen(&shown)),
                Some(State::Waiting(Wait::Input)),
                "{hint}"
            );
        }
        // The trust question at the start says "enter Confirm".
        let trust = "> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm";
        assert!(Antigravity.dialog_open(&screen(trust)));
    }

    #[test]
    fn conversation_words_above_the_input_box_do_not_open_a_dialog() {
        use crate::testing::screen;
        use tsumugi_model::{State, Wait};
        let gap = " ".repeat(40);
        let wide = "─".repeat(80);
        let conversation = [
            "● Checked the dialog rules:",
            "  Do you want to allow this command?",
            "  Requesting permission for: cargo test",
            "  Do you want to proceed?",
            "  Allow once  Always allow  Deny",
            "  ↑/↓ Navigate · enter Select · esc Skip",
            "  enter Submit · esc Back · enter Confirm",
            "  Enter to select · Esc to cancel",
            "  Thinking... (esc to interrupt)",
        ]
        .join("\n");
        for (rule, input) in [
            ("────", ">"),
            (wide.as_str(), "> first line\n  second line"),
        ] {
            let idle = format!(
                "{conversation}\n{rule}\n{input}\n{rule}\n? for shortcuts{gap}auto · Gemini 4 Neon · high"
            );
            assert!(!Antigravity.dialog_open(&screen(&idle)), "{idle}");
            assert_eq!(
                Antigravity.screen_state(&screen(&idle)),
                Some(State::Idle),
                "{idle}"
            );

            let working = format!(
                "{conversation}\n{rule}\n{input}\n{rule}\nesc to cancel{gap}auto · Gemini 4 Neon · high"
            );
            assert!(!Antigravity.dialog_open(&screen(&working)), "{working}");
            assert_eq!(
                Antigravity.screen_state(&screen(&working)),
                Some(State::Working),
                "{working}"
            );
        }

        // Real dialogs drawn in place of the input box below conversation still win.
        let permission = format!(
            "● Need approval\n────\nDo you want to allow `cargo test`?\n> Yes, allow once\n  Always allow\n  No, deny access\nesc to cancel{gap}auto · Gemini 4 Neon · high"
        );
        assert!(Antigravity.dialog_open(&screen(&permission)));
        assert_eq!(
            Antigravity.screen_state(&screen(&permission)),
            Some(State::Waiting(Wait::Permission))
        );

        // One that offers no "always allow" is not read as work by its footer.
        for asked in [
            "Requesting permission for: cargo test\n\n> 1. Yes\n  2. No",
            "cargo test\n\nDo you want to proceed?\n> 1. Yes\n  2. No",
            "Write a.txt\n\n> 1. Yes, allow creation\n  2. No, deny permission",
        ] {
            let shown = screen(&format!(
                "● Need approval\n────\n{asked}\nesc to cancel{gap}auto · Gemini 4 Neon · high"
            ));
            assert!(Antigravity.dialog_open(&shown), "{asked}");
            assert_eq!(
                Antigravity.screen_state(&shown),
                Some(State::Waiting(Wait::Permission)),
                "{asked}"
            );
        }

        let question = format!(
            "● Asking a question\n────\nQuestion 1/1: Pick one\n\n> 1. Red\n  2. Green\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel{gap}auto · Gemini 4 Hydrogen · low"
        );
        assert!(Antigravity.dialog_open(&screen(&question)));
        assert_eq!(
            Antigravity.screen_state(&screen(&question)),
            Some(State::Waiting(Wait::Input))
        );
    }

    #[test]
    fn a_dialog_drawn_below_the_input_box_holds_the_keys() {
        use crate::testing::screen;
        use tsumugi_model::{State, Wait};
        let rule = "─".repeat(80);
        // As agy draws it once a quota is used up, its input box still shown.
        let quota = format!(
            "{rule}\n> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)\n{rule}\nQuota limit reached  (Google AI Pro)\n\n> Upgrade to AI Ultra\n  Switch model\n  Not now\n\nKeyboard: ↑/↓ Navigate  enter Select  esc Close\n\n          auto · Gemini Neon · low"
        );
        let permission = format!(
            "{rule}\n>\n{rule}\nRequesting permission for: cargo test\n\n> 1. Yes\n  2. No\n\nesc to cancel          auto · Gemini Neon · low"
        );
        for (shown, wait) in [(quota, Wait::Input), (permission, Wait::Permission)] {
            assert!(Antigravity.dialog_open(&screen(&shown)), "{shown}");
            assert_eq!(
                Antigravity.screen_state(&screen(&shown)),
                Some(State::Waiting(wait)),
                "{shown}"
            );
        }
    }

    #[test]
    fn capabilities_login_and_rename_match_agy() {
        let capabilities = Antigravity.capabilities();
        assert!(capabilities.command_probe);
        assert!(capabilities.usage_limits);
        assert!(capabilities.shell_bang);
        assert_eq!(Antigravity.login_args(), ["login"]);
        assert_eq!(
            Antigravity.status_args(&AgentContext::builtin(Agent::Antigravity)),
            ["login", "--status"]
        );
        assert_eq!(
            Antigravity.rename_command(" fix "),
            Some("/rename fix".into())
        );
        assert_eq!(Antigravity.rename_command("   "), None);
    }
}
