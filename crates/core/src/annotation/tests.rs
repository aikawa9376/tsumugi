use super::*;

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

#[test]
fn undo_and_redo_restore_the_shape_list_including_clear_and_pin_removal() {
    let mut drawing = Drawing::default();
    drawing.add(Shape::pin(point(0.2, 0.2), Color::Red));
    drawing.add(Shape::pin(point(0.7, 0.7), Color::Blue));
    drawing.set_note(1, "Look here".into());
    let both = drawing.shapes().to_vec();
    drawing.remove_pin(0);
    assert_eq!(drawing.shapes(), &both[1..]);
    drawing.clear();
    assert!(drawing.shapes().is_empty());
    drawing.undo();
    assert_eq!(drawing.shapes(), &both[1..]);
    drawing.undo();
    assert_eq!(drawing.shapes(), both);
    drawing.redo();
    assert_eq!(drawing.shapes(), &both[1..]);
    drawing.add(Shape::pin(point(0.8, 0.8), Color::Yellow));
    assert!(!drawing.can_redo());
}

#[test]
fn pin_numbering_follows_placement_order_after_deletion_and_undo() {
    let mut drawing = Drawing::default();
    drawing.add(Shape::pin(point(0.25, 0.25), Color::Red));
    drawing.add(Shape::stroke(
        Tool::Arrow,
        point(0.1, 0.2),
        point(0.3, 0.4),
        Color::Red,
        Width::Thin,
    ));
    drawing.add(Shape::pin(point(0.5, 0.5), Color::Blue));
    drawing.set_note(2, "A & <B>".into());
    let size = Size {
        width: 400,
        height: 200,
    };
    let marks = svg_marks(drawing.shapes(), None, size);
    assert!(marks.contains(">2</text>"));
    assert!(marks.contains("A &amp; &lt;B&gt;"));
    drawing.remove_pin(0);
    let marks = svg_marks(drawing.shapes(), None, size);
    assert!(marks.contains(">1</text>"));
    assert!(!marks.contains(">2</text>"));
    assert_eq!(pin_at(drawing.shapes(), size, point(0.52, 0.5)), Some(1));
    drawing.undo();
    assert!(svg_marks(drawing.shapes(), None, size).contains(">2</text>"));
}

#[test]
fn zoom_and_pan_leave_the_coordinates_of_the_marks_unchanged() {
    let size = Size {
        width: 800,
        height: 200,
    };
    let from = point(0.25, 0.5);
    let to = point(1.5, -0.25);
    let shape = Shape::stroke(Tool::Rectangle, from, to, Color::Red, Width::Thin);
    let mut viewport = Viewport::default();
    let before = svg_marks(std::slice::from_ref(&shape), None, size);
    assert!(before.contains("x=\"200\" y=\"0\" width=\"600\" height=\"100\""));
    assert!(before.contains("stroke-width=\"3.2\""));
    let transform = viewport.transform(size);
    viewport.zoom(1);
    viewport.pan(12.0, -3.0);
    assert_ne!(viewport.transform(size), transform);
    assert_eq!(svg_marks(&[shape], None, size), before);
    viewport.fit();
    assert_eq!(viewport.transform(size), transform);
}

#[test]
fn saving_replaces_only_the_image_opened_and_keeps_its_attachment_position() {
    let mut paths = [
        "/first.png".into(),
        "/original.jpg".into(),
        "/original.jpg".into(),
    ];
    let opened = Slot {
        index: 2,
        path: "/original.jpg".into(),
    };
    assert!(opened.replace(&mut paths, "/flattened.png".into()));
    assert_eq!(
        paths.map(|p| p.to_string_lossy().into_owned()),
        ["/first.png", "/original.jpg", "/flattened.png",]
    );
}

#[test]
fn a_later_save_response_cannot_replace_a_changed_or_removed_attachment() {
    let mut paths = ["/first.png".into(), "/replacement.png".into()];
    let opened = Slot {
        index: 1,
        path: "/original.jpg".into(),
    };
    assert!(!opened.replace(&mut paths, "/flattened.png".into()));
    assert!(!opened.replace(&mut paths[..1], "/flattened.png".into()));
    assert_eq!(paths[1], PathBuf::from("/replacement.png"));
}

#[test]
fn reopening_uses_the_original_and_the_saved_marks_and_cancel_keeps_the_previous_save() {
    let original = std::sync::Arc::<[u8]>::from([1, 2, 3]);
    let mut first = Drawing::default();
    first.add(Shape::pin(point(0.5, 0.5), Color::Red));
    let saved = SavedEdit::new(original.clone(), &first);
    let mut reopened = saved.drawing();
    reopened.undo();
    assert!(reopened.shapes().is_empty());
    reopened.redo();
    assert_eq!(reopened.shapes(), first.shapes());
    reopened.clear();
    assert_eq!(saved.drawing().shapes(), first.shapes());
    assert_eq!(saved.original(), &original);
}

#[test]
fn annotation_keys_are_resolved_in_the_editor_only() {
    use crate::actions::Action;
    use crate::keymap::Keymap;
    use crate::overlay::{Holder, action_over};
    use tsumugi_model::Key;

    let keymap = Keymap::defaults();
    for (key, action) in [
        (Key::new("z").ctrl(), Action::AnnotationUndo),
        (Key::new("Z").ctrl().shift(), Action::AnnotationRedo),
        (Key::new("y").ctrl(), Action::AnnotationRedo),
        (Key::new("Enter"), Action::AnnotationSave),
        (Key::new("Enter").ctrl(), Action::AnnotationSave),
        (Key::new("Escape"), Action::AnnotationCancel),
    ] {
        assert_eq!(action_over(&keymap, Holder::Annotation, &key), Some(action));
    }
}
