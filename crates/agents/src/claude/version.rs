//! Which events a Claude Code can run hooks for, learnt from the version it
//! answers `--version` with: one that does not know an event refuses the
//! hooks it is named in, so the plugin names only what the release knows.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::AgentContext;

/// The first release with the hook for a turn that ended in an error.
const STOP_FAILURE: (u64, u64, u64) = (2, 1, 78);

/// How long the program may take to name its version.
const ASKED_FOR: Duration = Duration::from_secs(3);

/// How long an answer is kept: a release is replaced under the same command.
const KEPT: Duration = Duration::from_secs(600);

/// What each command last answered, by the command and its variables.
static ANSWERED: LazyLock<Mutex<HashMap<String, (Instant, bool)>>> =
    LazyLock::new(Default::default);

/// Whether the release that answered `--version` with `out` runs the hook
/// for a turn that failed; no for an answer that names no release.
fn knows_stop_failure(out: &str) -> bool {
    crate::opencode::version(out).is_some_and(|found| found >= STOP_FAILURE)
}

/// Whether the Claude Code `context` starts runs the hook for a turn that
/// failed. No when it cannot be asked within a few seconds, so that a program
/// that tells nothing is never given an event it may refuse.
pub(super) fn runs_stop_failure(context: &AgentContext) -> bool {
    let (program, args, env) = crate::launch_in(context, vec!["--version".into()], Vec::new());
    let key = format!("{program} {env:?}");
    if let Some((at, answer)) = ANSWERED.lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && at.elapsed() < KEPT
    {
        return *answer;
    }
    let answer = ask(&program, &args, &env).is_some_and(|out| knows_stop_failure(&out));
    ANSWERED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, (Instant::now(), answer));
    answer
}

/// What the program prints for `--version`, once it ended in time and well.
fn ask(program: &str, args: &[String], env: &[(String, String)]) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Claude);
    let mut child = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let begun = Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(status) => break status,
            None if begun.elapsed() >= ASKED_FOR => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    status.success().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_that_knows_the_event_is_told_from_one_that_does_not() {
        assert!(knows_stop_failure("2.1.78 (Claude Code)\n"));
        assert!(knows_stop_failure("2.1.339 (Claude Code)\n"));
        assert!(knows_stop_failure("2.2.0 (Claude Code)"));
        assert!(knows_stop_failure("3.0.0 (Claude Code)"));
        assert!(!knows_stop_failure("2.1.77 (Claude Code)"));
        assert!(!knows_stop_failure("2.0.45 (Claude Code)"));
        assert!(!knows_stop_failure("1.9.99"));
    }

    #[test]
    fn an_answer_that_names_no_release_is_taken_as_not_knowing() {
        assert!(!knows_stop_failure(""));
        assert!(!knows_stop_failure("claude: command not found"));
    }

    #[test]
    fn a_program_is_asked_once_and_one_that_cannot_be_run_is_not_given_the_event() {
        let context = AgentContext {
            launch: tsumugi_model::config::Launch {
                command: vec!["/nonexistent/claude".into()],
                ..Default::default()
            },
            ..AgentContext::builtin(tsumugi_model::Agent::Claude)
        };
        assert!(!runs_stop_failure(&context));
        assert!(!runs_stop_failure(&context));
    }
}
