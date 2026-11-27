//! The page's input script, run in Node.js against a stand-in page.

fn node(script: &str) {
    let output = std::process::Command::new("node")
        .arg(format!("{}/tests/{script}", env!("CARGO_MANIFEST_DIR")))
        .output()
        .expect("Node.js runs the page input regression");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The page must retain native controls and input-method keys.
#[test]
fn dialog_controls_and_input_method_selectors_keep_their_keys() {
    node("input_focus.cjs");
}

/// Super and the Insert keys paste and copy where the window edits itself.
#[test]
fn the_keys_the_window_edits_with_paste_and_copy() {
    node("input_edit.cjs");
}
