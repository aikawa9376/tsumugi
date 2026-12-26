//! A message handed to an idle Antigravity conversation through the API its
//! language server offers, which `agy agentapi send-message` speaks.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::{DeliveryFailure, Started};

/// How long `agy agentapi send-message` may take.
pub(super) const TIMEOUT: Duration = Duration::from_secs(15);

/// Where an Antigravity session's language server answers, which its hooks
/// are given in their environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// `host:port`.
    pub address: String,
    /// The token the language server asks for.
    pub csrf: String,
}

/// The variables `agy agentapi` reads to find the language server.
pub(super) fn environment(endpoint: &Endpoint) -> Vec<(String, String)> {
    vec![
        (ADDRESS.into(), endpoint.address.clone()),
        (CSRF.into(), endpoint.csrf.clone()),
    ]
}

/// The variable naming where the language server answers.
pub const ADDRESS: &str = "ANTIGRAVITY_LS_ADDRESS";
/// The variable holding the token the language server asks for.
pub const CSRF: &str = "ANTIGRAVITY_CSRF_TOKEN";

/// The arguments that hand `text` to `conversation`.
pub(super) fn args(conversation: &str, text: &str) -> Vec<String> {
    vec![
        "agentapi".into(),
        "send-message".into(),
        conversation.into(),
        text.into(),
    ]
}

/// Run `started`, which hands a message over, in `cwd`: it succeeds when the
/// program does.
pub(super) async fn run(
    started: Started,
    cwd: PathBuf,
    timeout: Duration,
) -> Result<(), DeliveryFailure> {
    use DeliveryFailure::{Rejected, Uncertain};
    let (program, args, env) = started;
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Agy);
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .envs(env)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Rejected(format!("cannot start Antigravity: {error}")))?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let result = tokio::time::timeout(timeout, async {
        let mut kept = Vec::new();
        let (status, _) = tokio::join!(child.wait(), async {
            let _ = (&mut stderr).take(16 * 1024).read_to_end(&mut kept).await;
        });
        let status = status
            .map_err(|error| Uncertain(format!("cannot observe Antigravity's send: {error}")))?;
        if status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&kept);
            Err(Rejected(format!(
                "Antigravity's send ended with {status}: {}",
                said.trim()
            )))
        }
    })
    .await;
    match result {
        Ok(result) => result,
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            Err(Uncertain(
                "Antigravity's send timed out; the message may have been handed over".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, started};

    #[test]
    fn the_message_goes_to_the_conversation_as_one_argument() {
        assert_eq!(
            args("c0ffee", "two words\nand a line"),
            [
                "agentapi",
                "send-message",
                "c0ffee",
                "two words\nand a line"
            ]
        );
    }

    #[tokio::test]
    async fn the_program_is_run_and_a_zero_exit_is_a_message_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let capture = dir.path().join("capture");
        let (_bin, agy) = program(
            "agy",
            &format!(
                "printf '%s|%s|%s|%s\\n' \"$1\" \"$3\" \"$ANTIGRAVITY_LS_ADDRESS\" \"$ANTIGRAVITY_CSRF_TOKEN\" > {}",
                capture.display()
            ),
        );
        let mut run_started = started(&agy, &[]);
        run_started.1 = args("c0ffee", "hello");
        run_started.2 = environment(&Endpoint {
            address: "127.0.0.1:4321".into(),
            csrf: "secret".into(),
        });
        run(run_started, dir.path().into(), Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(capture).unwrap(),
            "agentapi|c0ffee|127.0.0.1:4321|secret\n"
        );
    }

    #[tokio::test]
    async fn a_failing_or_missing_program_or_a_slow_one_is_not_a_message_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, failing) = program("agy", "echo 'no such conversation' >&2\nexit 3");
        let error = run(
            started(&failing, &[]),
            dir.path().into(),
            Duration::from_secs(10),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, DeliveryFailure::Rejected(ref said) if said.contains("no such conversation")),
            "{error:?}"
        );
        let missing = run(
            ("/no/such/agy".into(), Vec::new(), Vec::new()),
            dir.path().into(),
            Duration::from_secs(10),
        )
        .await;
        assert!(matches!(missing, Err(DeliveryFailure::Rejected(_))));
        let (_bin, slow) = program("agy", "sleep 30");
        let late = run(
            started(&slow, &[]),
            dir.path().into(),
            Duration::from_millis(200),
        )
        .await;
        assert!(matches!(late, Err(DeliveryFailure::Uncertain(_))));
    }
}
