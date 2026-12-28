//! The window's stylesheet, and the height of a terminal row: as tall as a
//! line of the console's font, measured each time the font changes.

use dioxus::prelude::*;

/// A line of the built-in font, until the font is measured.
pub const DEFAULT_CELL_HEIGHT: f64 = 17.0;

/// How tall a line of the console is, handed to the components that draw
/// cells through the context.
#[derive(Clone, Copy)]
pub struct CellHeight(pub Signal<f64>);

/// How tall a line of the console is, drawn again when it is measured anew.
pub fn use_cell_height() -> f64 {
    use_context::<CellHeight>().0()
}

/// The main window's stylesheet, an area to a file, in the order the
/// cascade needs.
pub const CSS: &str = concat!(
    include_str!("../assets/css/tokens.css"),
    include_str!("../assets/css/motion.css"),
    include_str!("../assets/css/base.css"),
    include_str!("../assets/css/chrome.css"),
    include_str!("../assets/css/desktop.css"),
    include_str!("../assets/css/tree.css"),
    include_str!("../assets/css/sidebar.css"),
    include_str!("../assets/css/content.css"),
    include_str!("../assets/css/board.css"),
    include_str!("../assets/css/browser.css"),
    include_str!("../assets/css/review.css"),
    include_str!("../assets/css/console.css"),
    include_str!("../assets/css/prompt.css"),
    include_str!("../assets/css/question.css"),
    include_str!("../assets/css/details.css"),
    include_str!("../assets/css/footer.css"),
    include_str!("../assets/css/controls-base.css"),
    include_str!("../assets/css/controls.css"),
    include_str!("../assets/css/launch.css"),
    include_str!("../assets/css/picker.css"),
    include_str!("../assets/css/keys-help.css"),
    include_str!("../assets/css/adding.css"),
    include_str!("../assets/css/connector-login.css"),
    include_str!("../assets/css/local-issues.css"),
    include_str!("../assets/css/lightbox.css"),
    include_str!("../assets/css/capture.css"),
    include_str!("../assets/css/switcher.css"),
    include_str!("../assets/css/floating.css"),
);

/// The Settings window's stylesheet, on the main window's colours, with the
/// main window's own inside the picture of the details panel, so the picture
/// is drawn as the panel is.
pub const SETTINGS_CSS: &str = concat!(
    include_str!("../assets/css/tokens.css"),
    include_str!("../assets/css/motion.css"),
    include_str!("../assets/css/controls-base.css"),
    include_str!("../assets/css/settings.css"),
    "@scope (.dl-preview) {\n",
    include_str!("../assets/css/base.css"),
    include_str!("../assets/css/chrome.css"),
    include_str!("../assets/css/tree.css"),
    include_str!("../assets/css/prompt.css"),
    include_str!("../assets/css/details.css"),
    include_str!("../assets/css/controls.css"),
    "}\n",
);

#[test]
fn desktop_motion_respects_reduced_motion() {
    assert!(CSS.contains(".desktop-header {\n  height: 36px"));
    assert!(CSS.contains("--dur-panel: 0ms"));
    assert!(CSS.contains(".content-windows:not(:has(.win ~ .win)) .win-bar"));
    assert_eq!(CSS.matches("@keyframes spin ").count(), 1);
}

#[test]
fn running_dots_breathe_and_ripple_together_unless_reduced_motion() {
    assert_eq!(CSS.matches("@keyframes work-ripple ").count(), 1);
    assert!(CSS.contains("animation: work-ripple var(--dur-ripple)"));
    assert_eq!(CSS.matches("@keyframes work-breathe ").count(), 1);
    assert!(CSS.contains("animation: work-breathe var(--dur-ripple)"));
    assert!(CSS.contains("--dur-ripple: 0ms"));
    assert!(CSS.contains(".work-elapsed { font-variant-numeric: tabular-nums"));
}

#[test]
fn all_work_marks_share_two_ticks_per_second() {
    assert!(CSS.contains("--dur-ripple: 2000ms"));
    assert!(CSS.contains("--tick-half: steps(2, end)"));
    assert!(CSS.contains("--tick-whole: steps(4, end)"));
    assert!(CSS.contains("--tick-spin: steps(4, end)"));
}

#[test]
fn what_plays_without_end_moves_in_steps() {
    let endless: Vec<_> = CSS
        .split([';', '{', '}'])
        .map(str::trim)
        .filter(|rule| rule.starts_with("animation:") && rule.ends_with("infinite"))
        .collect();
    assert!(!endless.is_empty());
    for rule in endless {
        assert!(
            rule.contains("var(--tick-") || rule.contains("step-end"),
            "{rule} draws the window on every frame"
        );
    }
}

#[test]
fn what_plays_without_end_stands_still_behind_another_window() {
    let resting: String = CSS
        .split('}')
        .filter(|rule| rule.contains(":root[data-away]"))
        .collect();
    assert!(resting.contains("animation: none !important"));
    for rule in CSS.split('}').filter(|rule| rule.contains("infinite")) {
        let selector = rule.rsplit("*/").next().unwrap().split('{').next().unwrap();
        let class = [
            "state-glyph",
            "standing-dot",
            "adding-spinner",
            "sidebar-tool",
            "screen-cursor",
        ]
        .into_iter()
        .find(|class| selector.contains(class));
        assert!(
            class.is_some_and(|class| resting.contains(class)),
            "{selector} plays on behind another window"
        );
    }
}

#[test]
fn marks_that_play_without_end_share_ticks_and_a_box_of_their_own() {
    // A spinner on another beat than the dots draws the window between them.
    assert!(!CSS.contains("animation: spin 1.2s"));
    assert!(CSS.contains("animation: spin var(--dur-ripple) var(--tick-spin) infinite"));
    let box_of_a_dot = CSS
        .split('}')
        .find(|rule| rule.contains(":not(.tree-count) {"))
        .expect("the dots of rows and tabs have a box");
    for part in [
        "contain: paint",
        "width: 18px",
        "height: 18px",
        "margin: -2.5px",
    ] {
        assert!(box_of_a_dot.contains(part), "{part}");
    }
}
