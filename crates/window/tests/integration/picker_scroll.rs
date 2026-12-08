//! The picker's scroll rules and the script run after its selection changes.

#[test]
fn scopes_remain_on_one_scrollable_line() {
    let css = include_str!("../../assets/css/picker.css");
    let rule = |selector: &str| {
        css.lines()
            .find(|line| line.starts_with(&format!("{selector} {{")))
            .unwrap()
    };
    let scopes = rule(".picker-scopes");
    assert!(scopes.contains("overflow-x: auto"), "{scopes}");
    assert!(!scopes.contains("flex-wrap: wrap"), "{scopes}");
    let scope = rule(".picker-scope");
    assert!(scope.contains("flex: 0 0 auto"), "{scope}");
    assert!(scope.contains("white-space: nowrap"), "{scope}");
}

#[test]
fn clicking_a_scope_keeps_the_query_field_focused() {
    let view = include_str!("../../src/picker/go.rs");
    let button = view.split("class: if i == aim.scope").nth(1).unwrap();
    let button = button.split("onclick:").next().unwrap();
    assert!(button.contains("onmousedown: move |e| e.prevent_default()"));
}

#[test]
fn selected_scope_and_row_are_brought_into_view() {
    let output = std::process::Command::new("node")
        .arg(format!(
            "{}/tests/picker_scroll.cjs",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("Node.js runs the picker scroll regression");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
