//! The models Claude Code accepts, asked of Claude Code itself with the same
//! request as its commands.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tsumugi_model::{Agent, ProviderModel, agent_efforts};

use super::{commands, control};
use crate::Started;

/// Read one line of Claude Code's output: `Some` once it is the answer, with
/// `None` inside when the answer lists no models.
pub fn reply(line: &str) -> Option<Option<Vec<ProviderModel>>> {
    let answer = match control::answer(line) {
        control::Answer::Success(v) => v,
        control::Answer::Refused => return Some(None),
        control::Answer::Other => return None,
    };
    let Some(list) = answer["models"].as_array() else {
        return Some(None);
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    // A Claude Code that never says whether a model takes an effort is one
    // that predates it, not one whose models take none.
    let says_effort = list.iter().any(|m| m.get("supportsEffort").is_some());
    Some(Some(
        list.iter()
            .filter(|m| m["value"].as_str().is_some_and(|v| !v.is_empty()))
            .map(|m| {
                let id = text(&m["value"]);
                ProviderModel {
                    resolved: m["resolvedModel"]
                        .as_str()
                        .filter(|r| !r.is_empty() && *r != id)
                        .map(Into::into),
                    name: m["displayName"].as_str().unwrap_or(&id).to_string(),
                    description: text(&m["description"]),
                    efforts: efforts(m, says_effort),
                    default_effort: None,
                    id,
                }
            })
            .collect(),
    ))
}

/// The efforts one listed model takes: the levels it names when it supports
/// effort, none when it does not, and what Claude Code accepts when it does
/// not say.
fn efforts(model: &Value, says_effort: bool) -> Vec<String> {
    if !says_effort {
        return agent_efforts(Agent::Claude)
            .iter()
            .map(|e| e.to_string())
            .collect();
    }
    if model["supportsEffort"].as_bool() != Some(true) {
        return Vec::new();
    }
    model["supportedEffortLevels"]
        .as_array()
        .map(|levels| {
            levels
                .iter()
                .filter_map(|l| l.as_str().filter(|l| !l.is_empty()))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Ask Claude Code, started by `start`, which models it accepts, giving up
/// after `timeout`; `None` for every failure.
pub async fn probe(
    start: impl FnOnce(Vec<String>) -> Started,
    dir: &Path,
    timeout: Duration,
) -> Option<Vec<ProviderModel>> {
    control::ask(start, dir, commands::REQUEST, timeout, reply).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{control_error, control_success, launching, program};

    fn answer() -> String {
        control_success(
            r#"{"commands":[],"models":[{"value":"default","resolvedModel":"claude-opus-5-5","displayName":"Default (recommended)","description":"Opus 5.5","supportsEffort":true,"supportedEffortLevels":["low","high","max"]},{"value":"claude-sonnet-4-6","resolvedModel":"claude-sonnet-4-6","displayName":"Sonnet 4.6","description":"Efficient","supportsEffort":false},{"value":""},{"displayName":"no value"}]}"#,
        )
    }

    #[test]
    fn the_answer_to_initialize_lists_the_models_with_what_they_resolve_to() {
        assert_eq!(
            reply(&answer()),
            Some(Some(vec![
                ProviderModel {
                    id: "default".into(),
                    resolved: Some("claude-opus-5-5".into()),
                    name: "Default (recommended)".into(),
                    description: "Opus 5.5".into(),
                    efforts: vec!["low".into(), "high".into(), "max".into()],
                    default_effort: None,
                },
                ProviderModel {
                    id: "claude-sonnet-4-6".into(),
                    resolved: None,
                    name: "Sonnet 4.6".into(),
                    description: "Efficient".into(),
                    efforts: Vec::new(),
                    default_effort: None,
                },
            ]))
        );
    }

    #[test]
    fn a_claude_code_that_never_says_what_takes_an_effort_is_taken_to_accept_them_all() {
        let old = control_success(r#"{"models":[{"value":"opus"}]}"#);
        let got = reply(&old).unwrap().unwrap();
        assert_eq!(got[0].efforts, ["low", "medium", "high", "xhigh", "max"]);
    }

    #[test]
    fn an_answer_without_models_or_an_error_lists_none() {
        let without = control_success(r#"{"commands":[]}"#);
        assert_eq!(reply(&without), Some(None));
        let error = control_error("nope");
        assert_eq!(reply(&error), Some(None));
    }

    #[test]
    fn other_messages_are_passed_over() {
        assert_eq!(reply(r#"{"type":"system","subtype":"init"}"#), None);
        assert_eq!(reply("not json"), None);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn the_probe_reads_the_models_from_claude_code() {
        let answer = answer();
        let (dir, claude) = program(
            "claude",
            &format!("read line\necho '{answer}'\nexec sleep 30"),
        );

        let got = probe(launching(&claude), dir.path(), Duration::from_secs(5)).await;

        assert_eq!(got.map(|m| m.len()), Some(2));
    }

    /// Needs a `claude` on PATH that is logged in, which CI has not.
    #[tokio::test]
    #[ignore = "needs Claude Code installed and logged in"]
    async fn claude_code_answers_with_the_models_it_accepts() {
        let got = probe(
            launching(Path::new("claude")),
            &std::env::temp_dir(),
            commands::PROBE_TIMEOUT,
        )
        .await
        .expect("an answer");
        assert!(got.iter().any(|m| m.id == "opus"), "{got:?}");
    }

    #[tokio::test]
    async fn a_missing_program_lists_nothing() {
        let got = probe(
            launching(Path::new("/nonexistent/claude")),
            Path::new("/"),
            Duration::from_secs(1),
        )
        .await;
        assert_eq!(got, None);
    }
}
