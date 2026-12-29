use super::*;
#[test]
fn picture_keeps_its_proportions_at_fit_and_zoom() {
    let image = egui::vec2(800., 400.);
    let room = egui::vec2(600., 200.);
    assert_eq!(fit(image, room, Zoom::FIT), egui::vec2(400., 200.));
    assert_eq!(
        fit(image, room, Zoom::FIT.zoom_in()),
        egui::vec2(500., 250.)
    );
}
#[test]
fn log_opens_on_the_error_or_the_tail() {
    assert_eq!(log_offset(Some(10), 20., 100.), 150.);
    assert_eq!(log_offset(Some(1), 20., 100.), 0.);
    assert_eq!(log_offset(None, 20., 100.), f32::MAX);
}
#[test]
fn markdown_zoom_scales_body_text_within_bounds() {
    assert_eq!(markdown_size(Zoom::FIT), 15.);
    assert!(markdown_size(Zoom::FIT.zoom_in()) > 15.);
    assert!(markdown_size(Zoom::FIT.zoom_out()) < 15.);
}
