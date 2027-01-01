use super::*;

fn find(text: &[u8], cols: u16) -> Vec<Hit> {
    let mut grid = felis_grid::Grid::new(6, cols);
    felis_vt::Parser::new().advance(&mut grid, text);
    scan(grid.screen())
}

#[test]
fn soft_wrapped_links_and_diagnostics_map_back_to_cells() {
    let hits = find(b"(https://abc.def)\r\npath/to/file.rs:123:45:match", 10);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].text, "https://abc.def");
    assert!(hits[0].contains((1, 5)));
    assert!(!hits[0].contains((1, 6)));
    assert_eq!(hits[1].text, "path/to/file.rs:123:45");
    assert!(hits[1].contains((4, 1)));
    assert!(!hits[1].contains((4, 2)));
    assert_eq!(
        location(&hits[1].text),
        ("path/to/file.rs", Some(123), Some(45))
    );
    assert_eq!(location("main.rs(12,3)"), ("main.rs", Some(12), Some(3)));
}

#[test]
fn osc_links_take_precedence_over_the_label() {
    let hits = find(
        b"\x1b]8;;https://real.org\x07https://fake.org\x1b]8;;\x07",
        10,
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text, "https://real.org");
    assert!(hits[0].contains((1, 3)));
}

#[test]
fn remote_paths_are_text_without_a_local_probe() {
    for path in ["src/main.rs:12", "/tmp/a", "file:///tmp/a", "~/file.rs"] {
        assert_eq!(resolve(path, None, |_| panic!()), Some(Target::Text));
    }
    assert_eq!(
        resolve("file://elsewhere/tmp/a", Some(Path::new("/")), |_| panic!()),
        None
    );
    assert_eq!(
        resolve("file:///tmp/my%20file", Some(Path::new("/")), |_| true),
        Some(Target::File("/tmp/my file".into(), None, None))
    );
}

#[test]
fn preview_hides_control_and_direction_overrides() {
    assert_eq!(clean("a\u{202e}b\u{2069}\r\n\x1b\u{061c}"), "ab");
}
#[test]
fn links_cannot_launch_local_programs() {
    assert!(!web("file:///etc/passwd"));
    assert!(!web("javascript:alert(0)"));
    assert!(web("https://example.org/test"));
}
