#[test]
fn reopening_an_overlay_cancels_its_exit_without_removing_its_replacement() {
    let output = std::process::Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/motion.cjs"))
        .output()
        .expect("Node.js runs the motion regression");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
