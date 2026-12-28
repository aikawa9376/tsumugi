//! An agent's program run once on a prompt, for the text it answers with:
//! its non-interactive mode, started as a session of the profile would be
//! and given up after a time. It is asked for text only; what it does in the
//! worktree meanwhile is up to the arguments the user's recipe gives it and
//! the prompt, which forbids committing and pushing.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tsumugi_model::Agent;

use crate::{AgentContext, Started, launch_in};

/// The longest a prompt is, in bytes: one argument of a program cannot be
/// longer than the system allows.
pub const MAX_PROMPT: usize = 120_000;

/// How long an agent has to answer.
pub const TIMEOUT: Duration = Duration::from_secs(300);

/// The arguments that run `agent` once on `prompt`, with `extra` from the
/// user's recipe ahead of it.
pub fn print_args(agent: Agent, extra: &[String], prompt: &str) -> Vec<String> {
    // `agy -p <prompt>` takes the immediately following token as the prompt,
    // so recipe flags must precede `-p`.
    if agent == Agent::Antigravity {
        let mut args = extra.to_vec();
        args.push("-p".into());
        args.push(prompt.to_string());
        return args;
    }
    let (lead, separator): (&[&str], bool) = match agent {
        Agent::Claude => (&["-p"], true),
        Agent::Codex => (&["exec"], true),
        Agent::Pi => (&["-p"], false),
        Agent::OpenCode => (&["run"], false),
        Agent::Cursor => (&["-p"], false),
        Agent::Antigravity => unreachable!(),
        // A command agent takes its prompt as it is.
        Agent::Generic => (&[], false),
    };
    let mut args: Vec<String> = lead.iter().map(|a| a.to_string()).collect();
    args.extend(extra.iter().cloned());
    if separator {
        args.push("--".into());
    }
    args.push(prompt.to_string());
    args
}

/// The text `started` prints in `dir`, or why there is none: it cannot
/// start, it ended badly, it did not end in `timeout` or it said nothing.
pub async fn run_once(
    (program, args, env): Started,
    dir: &Path,
    timeout: Duration,
) -> Result<String, String> {
    crate::count_agent(&program, &args);
    let child = tokio::process::Command::new(&program)
        .args(args)
        .envs(env)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start {program}: {e}"))?;
    let out = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("Cannot wait for {program}: {e}")),
        Err(_) => {
            return Err(format!(
                "{program} did not answer within {} seconds",
                timeout.as_secs()
            ));
        }
    };
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim();
        let said = if said.is_empty() { text.as_str() } else { said };
        let tail: Vec<&str> = said.lines().rev().take(5).collect();
        let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(match out.status.code() {
            Some(code) => format!("{program} ended with status {code}: {tail}"),
            None => format!("{program} was stopped: {tail}"),
        });
    }
    if text.is_empty() {
        return Err(format!("{program} answered nothing"));
    }
    Ok(text)
}

/// The arguments that run `agent` on `model`; none for an empty model, which
/// the agent chooses, and for an agent a model cannot be named to.
pub fn model_args(agent: Agent, model: &str) -> Vec<String> {
    match (agent, model.trim()) {
        (_, "") | (Agent::Generic, _) => Vec::new(),
        (_, model) => vec!["--model".into(), model.into()],
    }
}

/// Run the agent of `context` once in `dir` on `prompt`, with `extra`
/// arguments, and answer with its text.
pub async fn generate(
    context: &AgentContext,
    dir: &Path,
    extra: &[String],
    prompt: &str,
) -> Result<String, String> {
    generate_within(context, dir, extra, prompt, TIMEOUT).await
}

/// [`generate`], given up after `timeout`.
pub async fn generate_within(
    context: &AgentContext,
    dir: &Path,
    extra: &[String],
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    if prompt.len() > MAX_PROMPT {
        return Err(format!(
            "The prompt is {} bytes, more than the {MAX_PROMPT} an agent is run with; shorten the recipe's template",
            prompt.len()
        ));
    }
    let args = print_args(context.agent(), extra, prompt);
    run_once(launch_in(context, args, Vec::new()), dir, timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, started};

    #[cfg(unix)]
    #[tokio::test]
    async fn bot_picture_uses_stdin_and_removes_only_its_own_output() {
        let (home, fake) = program("draw", r#"
set -eu
test -z "$(ls -A)"
case " $* " in *" --ephemeral "*) ;; *) exit 1;; esac
cat > "$CODEX_HOME/input"
echo '{"type":"thread.started","thread_id":"01234567-1234-1234-1234-123456789abc"}'
out="$CODEX_HOME/generated_images/01234567-1234-1234-1234-123456789abc"
mkdir "$out"
printf pixels > "$out/a.png"
"#);
        let images = home.path().join("generated_images");
        std::fs::create_dir_all(images.join("other")).unwrap();
        let mut context = AgentContext::builtin(Agent::Codex);
        context.launch.command = vec![fake.display().to_string()];
        context.launch.env.insert("CODEX_HOME".into(), home.path().display().to_string());
        let hint = "$(exit 3)";
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(draw(&context, dir.path(), hint, 100).await.unwrap(), b"pixels");
        assert_eq!(std::fs::read_to_string(home.path().join("input")).unwrap(), hint);
        assert_eq!(std::fs::read_dir(images).unwrap().count(), 1);
        assert!(home.path().join("generated_images/other").is_dir());
    }

    #[test]
    fn bot_picture_rejects_non_thread_paths_and_explains_failures() {
        assert!(drawing_thread(r#"{"type":"thread.started","thread_id":"../other"}"#).is_none());
        assert!(drawing_problem("usage limit reached").contains("limit"));
        assert!(drawing_problem("image generation disabled").contains("disabled"));
        assert!(drawing_problem("401 Unauthorized").contains("Sign in"));
        assert!(drawing_problem("").contains("no image"));
    }

    #[test]
    fn a_model_is_named_to_an_agent_that_takes_one_and_left_out_when_empty() {
        assert_eq!(model_args(Agent::Claude, " haiku "), ["--model", "haiku"]);
        assert_eq!(
            model_args(Agent::Codex, "gpt-5-mini"),
            ["--model", "gpt-5-mini"]
        );
        assert!(model_args(Agent::Claude, "  ").is_empty());
        assert!(model_args(Agent::Generic, "x").is_empty());
    }

    #[test]
    fn each_agent_is_run_in_its_print_mode_with_the_recipe_s_arguments_before_the_prompt() {
        let extra = vec!["--model".to_string(), "x".to_string()];
        assert_eq!(
            print_args(Agent::Claude, &extra, "go"),
            ["-p", "--model", "x", "--", "go"]
        );
        assert_eq!(
            print_args(Agent::Codex, &extra, "go"),
            ["exec", "--model", "x", "--", "go"]
        );
        for agent in [Agent::Pi, Agent::Cursor] {
            assert_eq!(print_args(agent, &[], "go"), ["-p", "go"]);
        }
        assert_eq!(print_args(Agent::OpenCode, &[], "go"), ["run", "go"]);
        assert_eq!(
            print_args(Agent::Antigravity, &extra, "go"),
            ["--model", "x", "-p", "go"]
        );
    }

    #[test]
    fn a_prompt_that_looks_like_an_option_is_still_the_prompt_for_agents_that_take_a_separator() {
        let args = print_args(Agent::Claude, &[], "--dangerous");
        assert_eq!(args.last().unwrap(), "--dangerous");
        assert_eq!(args[args.len() - 2], "--");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn what_the_program_printed_is_the_text_trimmed() {
        let (dir, p) = program("cli", "printf '  core: add it\\n\\nwhy\\n\\n'");
        let text = run_once(started(&p, &[]), dir.path(), Duration::from_secs(5)).await;
        assert_eq!(text.unwrap(), "core: add it\n\nwhy");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_program_that_fails_says_what_it_wrote_to_its_error_output() {
        let (dir, p) = program("cli", "echo 'not logged in' >&2\nexit 3");
        let wrong = run_once(started(&p, &[]), dir.path(), Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(
            wrong.contains("status 3") && wrong.contains("not logged in"),
            "{wrong}"
        );
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_program_that_says_nothing_or_too_late_gives_no_text() {
        let (dir, p) = program("cli", "exit 0");
        let wrong = run_once(started(&p, &[]), dir.path(), Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(wrong.contains("answered nothing"), "{wrong}");
        let (dir, p) = program("slow", "exec sleep 30");
        let wrong = run_once(started(&p, &[]), dir.path(), Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(wrong.contains("did not answer"), "{wrong}");
    }

    #[tokio::test]
    async fn a_program_that_cannot_start_says_so() {
        let missing = started(Path::new("/nonexistent/tsumugi-test-cli"), &[]);
        let wrong = run_once(missing, Path::new("/"), Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(wrong.contains("Cannot start"), "{wrong}");
    }

    #[tokio::test]
    async fn a_prompt_too_long_for_an_argument_is_refused_before_anything_runs() {
        let wrong = generate(
            &AgentContext::builtin(Agent::Claude),
            Path::new("/"),
            &[],
            &"x".repeat(MAX_PROMPT + 1),
        )
        .await
        .unwrap_err();
        assert!(wrong.contains("shorten"), "{wrong}");
    }
}
