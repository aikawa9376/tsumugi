use super::super::{Effect, Msg, Start, ViewState};
use super::*;

fn row(day: u64, build: &str, ms: u64) -> Sample {
    Sample {
        day,
        build: build.into(),
        action: Kind::PickerInput,
        working: true,
        paint_us: ms * 1000,
        handling_us: ms * 500,
    }
}

#[test]
fn picker_text_and_paths_never_reach_the_log() {
    let state = ViewState::default();
    let start = Start::new(&Msg::PickerQuery("secret /private/path".into()), &state).unwrap();
    let action = start.kind(&state, &[]).unwrap();
    let sample = Sample {
        action,
        ..row(100, "v1", 1)
    };
    assert_eq!(
        serde_json::to_value(sample).unwrap(),
        serde_json::json!({
            "day":100,"action":"picker_input","build":"v1","working":true,"paint_us":1000,"handling_us":500
        })
    );
}

#[test]
fn only_input_routed_to_the_prompt_is_sampled() {
    let state = ViewState::default();
    let start = Start::new(
        &Msg::Text {
            text: "secret".into(),
            pasted: false,
        },
        &state,
    )
    .unwrap();
    assert_eq!(
        start.kind(
            &state,
            &[Effect::PaneText {
                text: "secret".into(),
                pasted: false
            }]
        ),
        None
    );
    assert_eq!(
        start.kind(&state, &[Effect::PaneKey(tsumugi_model::Key::new("a"))]),
        None
    );
    assert_eq!(
        start.kind(
            &state,
            &[Effect::PromptText {
                text: "secret".into(),
                pasted: false
            }]
        ),
        Some(Kind::PromptInput)
    );
    assert_eq!(
        start.kind(&state, &[Effect::PromptKey(tsumugi_model::Key::new("b"))]),
        None
    );
}

#[test]
fn expired_days_are_hidden_then_removed_on_write_and_torn_lines_are_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("metrics");
    append(&dir, 10, &[row(10, "old", 10)]).unwrap();
    append(&dir, 11, &[row(11, "kept", 20)]).unwrap();
    let file = dir.join("11.jsonl");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&dir, &file] {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    OpenOptions::new()
        .append(true)
        .open(file)
        .unwrap()
        .write_all(b"{broken")
        .unwrap();
    let old = dir.join("10.jsonl");
    assert_eq!(report(&dir, 100, 90).unwrap().len(), 1);
    assert!(old.exists());
    append(&dir, 100, &[row(100, "now", 1)]).unwrap();
    assert!(!old.exists());
    assert_eq!(report(&dir, 100, 1).unwrap().len(), 1);
    assert_eq!(report(&dir, 100, 90).unwrap().len(), 2);
}

#[test]
fn builds_are_compared_within_each_action_in_milliseconds() {
    let tmp = tempfile::tempdir().unwrap();
    let mut batch: Vec<_> = (1..=21).map(|ms| row(20, "a", ms)).collect();
    batch.push(row(20, "b", 80));
    batch.push(Sample {
        action: Kind::TabSwitch,
        ..row(20, "a", 40)
    });
    append(tmp.path(), 20, &batch).unwrap();
    let rows = report(tmp.path(), 20, 90).unwrap();
    assert_eq!(rows.len(), 3);
    let a = rows.iter().find(|r| r.count == 21).unwrap();
    assert_eq!(a.paint_ms.median, 11.);
    assert_eq!(a.paint_ms.p95, 20.);
    assert_eq!(a.paint_ms.max, 21.);
    assert_eq!(a.handling_ms.median, 5.5);
    assert_eq!(a.working, 21);
}

#[test]
fn metrics_options_accept_positive_days_and_json_in_either_order() {
    assert_eq!(
        options(&["--json".into(), "--days".into(), "7".into()]),
        Some((7, true))
    );
    assert_eq!(options(&["--days".into(), "0".into()]), None);
    assert_eq!(options(&["--days".into()]), None);
    assert_eq!(options(&[]), Some((90, false)));
}
