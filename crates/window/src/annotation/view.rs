use dioxus::prelude::*;
use serde::Deserialize;
use tsumugi_core::actions::Action;
use tsumugi_core::annotation::{NOTE_LIMIT, Point, Shape, pin_at, svg_marks};
use tsumugi_core::overlay::{Holder, action_over};

use super::{Color, Editor, Note, Session, Tool, Width, action};
use crate::shell::Ui;

#[component]
pub(crate) fn Annotation() -> Element {
    let ui = use_context::<Ui>();
    let session = ui.local.annotation;
    let act = use_callback({
        let ui = ui.clone();
        move |command| action(&ui, command)
    });
    let state = session.read();
    let Some(editor) = &state.editor else {
        return rsx! {};
    };
    let name = crate::attach::chip_name(&editor.slot.path);
    let editing = editor.image.is_some() && !editor.saving;
    let mut controls = session;
    let keydown = move |event: KeyboardEvent| {
        event.stop_propagation();
        let Some(key) = crate::keys::of_field(&event) else {
            return;
        };
        if let Some(command) = action_over(&ui.app.chrome.peek().keymap, Holder::Annotation, &key) {
            event.prevent_default();
            act.call(command);
        }
    };
    rsx! {
        div { class: "lightbox annotation-overlay",
            div { class: "lightbox-frame annotation-frame",
                role: "dialog", aria_modal: "true", aria_label: "Annotate image",
                tabindex: "-1", onkeydown: keydown,
                onmounted: move |event| async move { let _ = event.data().set_focus(true).await; },
                header { class: "lightbox-bar annotation-heading",
                    span { class: "lightbox-name", "{name}" }
                    span { class: "lightbox-spacer" }
                    button { class: "annotation-button", disabled: editor.saving,
                        onclick: move |_| act.call(Action::AnnotationCancel), "Cancel" }
                    button { class: "annotation-button annotation-save", disabled: !editing,
                        onclick: move |_| act.call(Action::AnnotationSave),
                        if editor.saving { "Saving…" } else { "Save image" }
                    }
                }
                div { class: "annotation-tools",
                    div { class: "annotation-group", role: "group", aria_label: "Tool",
                        for (tool, title) in [
                            (Tool::Pen, "Pen"), (Tool::Rectangle, "Rectangle"),
                            (Tool::Arrow, "Arrow"), (Tool::Pin, "Pin"), (Tool::Pan, "Pan"),
                        ] {
                            button { class: "annotation-button", disabled: !editing,
                                aria_pressed: editor.tool == tool,
                                onclick: move |_| edit(&mut controls, |ed| {
                                    ed.commit_note();
                                    ed.note = None;
                                    ed.tool = tool;
                                    ed.active = None;
                                }),
                                "{title}"
                            }
                        }
                    }
                    div { class: "annotation-group", role: "group", aria_label: "Color",
                        for (color, title) in [(Color::Red, "Red"), (Color::Yellow, "Yellow"), (Color::Blue, "Blue")] {
                            button { class: "annotation-button annotation-color", disabled: !editing,
                                title, aria_label: title, aria_pressed: editor.color == color,
                                onclick: move |_| edit(&mut controls, |ed| ed.color = color),
                                span { style: "background: {color.hex()}" }
                            }
                        }
                    }
                    div { class: "annotation-group", role: "group", aria_label: "Stroke width",
                        for (width, title) in [(Width::Thin, "Thin"), (Width::Thick, "Thick")] {
                            button { class: "annotation-button", disabled: !editing,
                                aria_pressed: editor.width == width,
                                onclick: move |_| edit(&mut controls, |ed| ed.width = width),
                                "{title}"
                            }
                        }
                    }
                    div { class: "annotation-group", role: "group", aria_label: "Edit history",
                        button { class: "annotation-button", disabled: !editing || !editor.drawing.can_undo(),
                            onclick: move |_| act.call(Action::AnnotationUndo), "Undo" }
                        button { class: "annotation-button", disabled: !editing || !editor.drawing.can_redo(),
                            onclick: move |_| act.call(Action::AnnotationRedo), "Redo" }
                        button { class: "annotation-button", disabled: !editing || editor.drawing.shapes().is_empty(),
                            onclick: move |_| edit(&mut controls, |ed| {
                                ed.commit_note();
                                ed.note = None;
                                ed.active = None;
                                ed.drawing.clear();
                            }), "Clear"
                        }
                    }
                    div { class: "annotation-group", role: "group", aria_label: "Zoom",
                        button { class: "annotation-button", disabled: !editing, aria_label: "Zoom out",
                            onclick: move |_| edit(&mut controls, |ed| ed.viewport.zoom(-1)), "−" }
                        button { class: "annotation-button", disabled: !editing, title: "Fit image",
                            aria_label: "Fit image", onclick: move |_| edit(&mut controls, |ed| ed.viewport.fit()),
                            "{editor.viewport.percent()}%"
                        }
                        button { class: "annotation-button", disabled: !editing, aria_label: "Zoom in",
                            onclick: move |_| edit(&mut controls, |ed| ed.viewport.zoom(1)), "+" }
                    }
                }
                if let Some(note) = &editor.note {
                    div { class: "annotation-note",
                        input { class: "adding-input", aria_label: "Pin note",
                            disabled: !editing, placeholder: "Pin note (optional)", maxlength: NOTE_LIMIT as i64,
                            value: note.text.clone(),
                            oninput: move |event| edit(&mut controls, |ed| {
                                if let Some(note) = &mut ed.note { note.text = event.value(); }
                            }),
                            onblur: move |_| edit(&mut controls, Editor::commit_note),
                        }
                        button { class: "annotation-button", disabled: !editing,
                            onclick: move |_| edit(&mut controls, |ed| {
                                if let Some(note) = ed.note.take() { ed.drawing.remove_pin(note.index); }
                            }), "Remove pin"
                        }
                    }
                }
                if let Some(error) = &editor.error {
                    p { class: "annotation-error", role: "alert", "{error}" }
                }
                if let Some(source) = &editor.image {
                    {
                        let size = source.size();
                        let bounds = format!("0 0 {} {}", size.width, size.height);
                        let transform = editor.viewport.transform(size);
                        let marks = svg_marks(editor.drawing.shapes(), editor.active.as_ref(), size);
                        let id = editor.id;
                        let stage = format!("annotation-stage-{id}");
                        let query = format!("const stage = document.getElementById('{stage}');\n{POINTERS}");
                        rsx! {
                            svg { key: "{stage}", id: "{stage}", class: "annotation-stage",
                                role: "img", "aria-label": "Image canvas",
                                "data-pan": if editor.tool == Tool::Pan { "true" } else { "false" },
                                view_box: "{bounds}",
                                onmounted: move |_| {
                                    let query = query.clone();
                                    spawn(async move { pointers(query, session, id).await; });
                                },
                                g { class: "annotation-image", transform: "{transform}",
                                    svg { width: "{size.width}", height: "{size.height}", view_box: "{bounds}", overflow: "hidden",
                                        image { width: "{size.width}", height: "{size.height}", href: "{source.preview}" }
                                        g { dangerous_inner_html: marks }
                                    }
                                }
                            }
                        }
                    }
                } else if editor.error.is_none() {
                    p { class: "annotation-loading", role: "status", "Opening image…" }
                }
            }
        }
    }
}

fn edit(state: &mut Signal<Session>, change: impl FnOnce(&mut Editor)) {
    if let Some(editor) = state.write().editor.as_mut().filter(|ed| !ed.saving) {
        change(editor);
    }
}

const POINTERS: &str = include_str!("../../assets/js/annotation.js");

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Pointer {
    Start { x: f64, y: f64 },
    Move { x: f64, y: f64 },
    End { x: f64, y: f64 },
    Cancel,
    Pan { dx: f64, dy: f64 },
    Zoom { direction: i8 },
}

async fn pointers(query: String, mut state: Signal<Session>, id: u64) {
    let mut channel = document::eval(&query);
    while let Ok(pointer) = channel.recv::<Pointer>().await {
        if state.peek().editor.as_ref().is_none_or(|ed| ed.id != id) {
            break;
        }
        edit(&mut state, |editor| match pointer {
            Pointer::Start { x, y } => start(editor, Point::new(x, y)),
            Pointer::Move { x, y } => {
                if let Some(stroke) = &mut editor.active {
                    stroke.extend(Point::new(x, y));
                }
            }
            Pointer::End { x, y } => {
                if let Some(mut stroke) = editor.active.take() {
                    stroke.extend(Point::new(x, y));
                    editor.drawing.add(stroke);
                }
            }
            Pointer::Cancel => editor.active = None,
            Pointer::Pan { dx, dy } => editor.viewport.pan(dx, dy),
            Pointer::Zoom { direction } => editor.viewport.zoom(direction),
        });
    }
}

fn start(editor: &mut Editor, point: Point) {
    editor.commit_note();
    editor.note = None;
    match editor.tool {
        Tool::Pin => {
            let Some(source) = &editor.image else {
                return;
            };
            let index =
                pin_at(editor.drawing.shapes(), source.size(), point).unwrap_or_else(|| {
                    let index = editor.drawing.shapes().len();
                    editor.drawing.add(Shape::pin(point, editor.color));
                    index
                });
            let text = editor.drawing.shapes()[index]
                .note()
                .unwrap_or_default()
                .to_owned();
            editor.note = Some(Note { index, text });
        }
        Tool::Pan => {}
        tool => {
            editor.active = Some(Shape::stroke(
                tool,
                point,
                point,
                editor.color,
                editor.width,
            ))
        }
    }
}
