//! Account quota usage from `agy usage --json`.

use std::path::Path;
use std::time::Duration;

use crate::usage::{Limit, Severity, Window};

const THIRD_PARTY: &str = "Claude and GPT models";

fn named_windows(group: &str) -> (Window, Window) {
    (
        Window::Other(format!("5 h · {group}")),
        Window::WeekOf(group.into()),
    )
}

pub(super) fn windows(model: &str) -> (Window, Window) {
    let model = model.to_ascii_lowercase();
    if model.starts_with("claude-") || model.starts_with("gpt-") {
        named_windows(THIRD_PARTY)
    } else {
        (Window::Session, Window::Week)
    }
}

/// Parse `agy usage --json` output into quota limits.
pub(super) fn parse(out: &str) -> Option<Vec<Limit>> {
    let value = crate::login::first_json(out)?;
    if value["status"].as_str() != Some("SUCCESS") {
        return None;
    }
    let groups = value["command"]["data"]["groups"].as_array()?;
    let mut found = Vec::new();
    for group in groups {
        let group_name = group["name"].as_str().unwrap_or_default().trim();
        let Some(buckets) = group["buckets"].as_array() else {
            continue;
        };
        let mut group_limits: Vec<(u8, Limit)> = Vec::new();
        for bucket in buckets {
            let Some(remaining) = bucket["remaining_fraction"]
                .as_f64()
                .filter(|f| f.is_finite())
            else {
                continue;
            };
            let percent = ((1.0 - remaining) * 100.0).clamp(0.0, 100.0);
            let id = bucket["id"].as_str().unwrap_or_default();
            let window_kind = bucket["window"].as_str().unwrap_or_default();
            let primary_group = id.starts_with("gemini-")
                || group_name == "Gemini Models"
                || (groups.len() == 1 && group_name != THIRD_PARTY && !id.starts_with("3p-"));
            let (rank, window) = match window_kind {
                "5h" if primary_group => (0, Window::Session),
                "weekly" if primary_group => (1, Window::Week),
                "5h" if group_name.is_empty() => (0, Window::Other("5 h".into())),
                "weekly" if group_name.is_empty() => (1, Window::Week),
                "5h" => (0, named_windows(group_name).0),
                "weekly" => (1, named_windows(group_name).1),
                other => (
                    2,
                    Window::Other(if group_name.is_empty() {
                        other.into()
                    } else {
                        format!("{other} · {group_name}")
                    }),
                ),
            };
            let resets_ms = bucket["reset_time"]
                .as_str()
                .and_then(crate::time::epoch_ms)
                .filter(|ms| *ms > 0);
            group_limits.push((
                rank,
                Limit {
                    window,
                    percent,
                    resets_ms,
                    severity: if percent >= 90.0 {
                        Severity::Critical
                    } else if percent >= 80.0 {
                        Severity::Warning
                    } else {
                        Severity::Normal
                    },
                },
            ));
        }
        group_limits.sort_by_key(|(rank, _)| *rank);
        found.extend(group_limits.into_iter().map(|(_, limit)| limit));
    }
    Some(found)
}

/// Ask `agy usage --json` for account quota limits.
pub(super) async fn probe(
    start: crate::Started,
    dir: &Path,
    timeout: Duration,
) -> Option<Vec<Limit>> {
    let out = crate::output(start, dir, timeout).await.ok()??;
    if !out.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, started};
    use serde_json::json;

    #[test]
    fn gemini_and_third_party_buckets_are_mapped_with_5h_before_weekly() {
        let payload = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.15, "reset_time": "2026-12-15T02:50:45Z"},
                                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.93, "reset_time": "2026-12-08T07:50:45Z"}
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 0.05, "reset_time": "1970-01-01T00:00:00Z"},
                                {"id": "3p-5h", "window": "5h", "remaining_fraction": 1.0, "reset_time": "1970-01-01T00:00:00Z"}
                            ]
                        }
                    ]
                }
            }
        });
        let got = parse(&payload.to_string()).unwrap();
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].window, Window::Session);
        assert!((got[0].percent - 7.0).abs() < 0.01);
        assert_eq!(got[0].severity, Severity::Normal);
        assert!(got[0].resets_ms.is_some());

        assert_eq!(got[1].window, Window::Week);
        assert!((got[1].percent - 85.0).abs() < 0.01);
        assert_eq!(got[1].severity, Severity::Warning);
        assert!(got[1].resets_ms.is_some());

        assert_eq!(
            got[2].window,
            Window::Other("5 h · Claude and GPT models".into())
        );
        assert!((got[2].percent - 0.0).abs() < 0.01);
        assert_eq!(got[2].resets_ms, None, "epoch zero means no reset time");

        assert_eq!(
            got[3].window,
            Window::WeekOf("Claude and GPT models".into())
        );
        assert!((got[3].percent - 95.0).abs() < 0.01);
        assert_eq!(got[3].severity, Severity::Critical);
        assert_eq!(got[3].resets_ms, None);
    }

    #[test]
    fn the_model_selects_the_same_pair_even_when_only_one_group_is_read() {
        use crate::AgentAdapter;
        let agent = super::super::Antigravity;
        let payload = json!({"status":"SUCCESS","command":{"data":{"groups":[{
            "name":"Claude and GPT models","buckets":[
                {"id":"3p-5h","window":"5h","remaining_fraction":0.0},
                {"id":"3p-weekly","window":"weekly","remaining_fraction":0.5}
            ]
        }]}}});
        let limits = parse(&payload.to_string()).unwrap();
        for model in ["claude-opus-5-5", "gpt-oss-120b-medium"] {
            let pair = agent.usage_windows(model);
            assert_eq!(pair.0, limits[0].window);
            assert_eq!(pair.1, limits[1].window);
            assert_ne!(pair.0, Window::Session);
        }
        for model in ["", "gemini-4-neon-high"] {
            assert_eq!(agent.usage_windows(model), (Window::Session, Window::Week));
        }
    }

    #[test]
    fn non_success_or_malformed_output_is_unknown() {
        assert_eq!(parse(r#"{"status":"ERROR"}"#), None);
        assert_eq!(parse("not json"), None);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn the_probe_parses_usage_json() {
        let (dir, agy) = program(
            "agy",
            r#"test "$1" = usage && test "$2" = --json || exit 1
echo '{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.75,"reset_time":"2026-12-08T07:50:45Z"}]}]}}}'
"#,
        );
        let got = probe(
            started(&agy, &["usage", "--json"]),
            dir.path(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].window, Window::Session);
        assert!((got[0].percent - 25.0).abs() < 0.01);
    }
}
