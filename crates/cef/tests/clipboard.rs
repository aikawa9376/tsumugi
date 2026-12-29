#[test]
fn wayland_copies_only_user_requested_plain_text() {
    let output = std::process::Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clipboard.cjs"))
        .output()
        .expect("Node.js runs the clipboard regression");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn wayland_paste_uses_the_original_writer_and_only_falls_back_on_request() {
    assert!(
        std::process::Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/paste.cjs"))
            .status()
            .unwrap()
            .success()
    );
}
