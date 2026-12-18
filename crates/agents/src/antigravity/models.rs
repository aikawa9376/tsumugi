//! The models Antigravity CLI lists via `agy models`.

use std::path::Path;
use std::time::Duration;

use tsumugi_model::{Agent, ProviderModel, agent_efforts, model_fixes_effort};

/// Parse the lines `agy models` prints into provider models.
/// `agy models` writes spinner updates terminated by `\r` before each real
/// line, so only the final segment after the last `\r` is read.
pub(super) fn parse(out: &str) -> Vec<ProviderModel> {
    let mut models = Vec::new();
    for raw in out.split('\n') {
        let line = raw.rsplit('\r').next().unwrap_or(raw).trim();
        if line.is_empty() {
            continue;
        }
        let Some((id, rest)) = split_columns(line) else {
            continue;
        };
        if !looks_like_id(id) {
            continue;
        }
        let name = rest.trim();
        let name = if name.is_empty() { id } else { name };
        models.push(ProviderModel {
            id: id.to_string(),
            resolved: None,
            name: name.to_string(),
            description: String::new(),
            efforts: if model_fixes_effort(Agent::Antigravity, id) {
                Vec::new()
            } else {
                agent_efforts(Agent::Antigravity)
                    .iter()
                    .map(|e| e.to_string())
                    .collect()
            },
            default_effort: None,
        });
    }
    models
}

/// Split `<id>  <Display Name>` on the first run of whitespace.
fn split_columns(line: &str) -> Option<(&str, &str)> {
    let end = line.find(char::is_whitespace)?;
    let (id, rest) = line.split_at(end);
    Some((id, rest.trim_start()))
}

/// Whether `id` looks like a model slug (`gemini-4-neon-high`, `gpt-oss-120b-medium`, ...):
/// lowercase ASCII letters, digits, hyphens, dots, slashes or underscores,
/// starting with an ASCII alphanumeric character.
fn looks_like_id(id: &str) -> bool {
    let Some(first) = id.bytes().next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && id.len() >= 2
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._/:".contains(&b))
}

/// Ask `agy models` what models the account accepts.
pub(super) async fn probe(
    start: crate::Started,
    dir: &Path,
    timeout: Duration,
) -> Option<Vec<ProviderModel>> {
    let out = crate::output(start, dir, timeout).await.ok()??;
    if !out.status.success() {
        return None;
    }
    let models = parse(&String::from_utf8_lossy(&out.stdout));
    (!models.is_empty()).then_some(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, started};

    #[test]
    fn spinner_frames_are_stripped_and_model_ids_with_display_names_are_parsed() {
        let out = "\r⠋ Fetching available models...\r⠙ Fetching available models...\r                                        \rgemini-4-neon-high             Gemini 4 Neon (High)\nclaude-sonnet-5-5-high         Claude Sonnet 5.5 (High)\ngpt-oss-120b-medium            GPT-OSS 120B (Medium)\n";
        let got = parse(out);
        assert_eq!(
            got.iter()
                .map(|m| (m.id.as_str(), m.name.as_str()))
                .collect::<Vec<_>>(),
            [
                ("gemini-4-neon-high", "Gemini 4 Neon (High)"),
                ("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)"),
                ("gpt-oss-120b-medium", "GPT-OSS 120B (Medium)"),
            ]
        );
        assert!(got.iter().all(|model| model.efforts.is_empty()));
    }

    #[test]
    fn only_a_final_effort_suffix_fixes_the_effort() {
        for effort in agent_efforts(Agent::Antigravity) {
            let got = parse(&format!("model-{effort}  Model"));
            assert!(got[0].efforts.is_empty());
        }
        let got = parse("model-high-preview  Preview");
        assert_eq!(
            got[0].efforts,
            ["none", "low", "medium", "high", "xhigh", "max"]
        );
    }

    #[test]
    fn headings_and_errors_are_skipped() {
        let out = "Available models:\n\nError: not logged in\ngemini-3-flash   Gemini 3 Flash\n";
        let got = parse(out);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "gemini-3-flash");
        assert_eq!(got[0].name, "Gemini 3 Flash");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn the_probe_runs_models_and_returns_none_on_failure_or_empty() {
        let (dir, ok) = program(
            "agy",
            r#"test "$1" = models || exit 1
printf '\r⠋ Fetching...\rgemini-4-neon-high   Gemini 4 Neon (High)\n'
"#,
        );
        let got = probe(
            started(&ok, &["models"]),
            dir.path(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "gemini-4-neon-high");

        let (dir, fail) = program("agy", "exit 1");
        assert_eq!(
            probe(
                started(&fail, &["models"]),
                dir.path(),
                Duration::from_secs(5)
            )
            .await,
            None
        );
    }
}
