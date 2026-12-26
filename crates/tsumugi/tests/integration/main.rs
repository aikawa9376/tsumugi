#[cfg(unix)]
#[path = "../support/isolated.rs"]
mod isolated;
#[path = "../support/mod.rs"]
mod support;

#[cfg(unix)]
mod local_issues;
mod opencode;
mod own_logins;
mod pi;
#[cfg(unix)]
mod ports;
mod product;
#[cfg(unix)]
mod saved_commands;

#[cfg(all(unix, feature = "desktop"))]
#[test]
fn metrics_reads_the_window_state_without_starting_a_host() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("state/tsumugi/metrics");
    std::fs::create_dir_all(&dir).unwrap();
    let day = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 86400;
    let sample = serde_json::json!({"day":day,"action":"tab_switch","working":true,"build":"v1 (123abcd)","paint_us":12345,"handling_us":250});
    std::fs::write(dir.join(format!("{day}.jsonl")), format!("{sample}\n")).unwrap();
    let out = isolated::isolated(temp.path())
        .args(["metrics", "--days", "2", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    let rows: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rows[0]["build"], "v1 (123abcd)");
    assert_eq!(rows[0]["paint_ms"]["median"], 12.345);
    assert!(!temp.path().join("work.sock").exists());
}
