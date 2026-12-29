use super::*;

#[test]
fn page_cursors_have_gtk_names(){
    assert_eq!(cursor(CursorType::HAND),"pointer");
    assert_eq!(cursor(CursorType::IBEAM),"text");
    assert_eq!(cursor(CursorType::POINTER),"default");
}

#[test]
fn page_zoom_is_only_taken_with_control(){
    assert!(zoom(187,0).is_none());
    assert_eq!(zoom(187,6),Some(ZoomCommand::IN));
    assert_eq!(zoom(48,4),Some(ZoomCommand::RESET));
}
