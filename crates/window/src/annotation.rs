//! An image editor for a prompt or form attachment.

mod render;
mod staging;
mod view;

use std::path::PathBuf;
use std::sync::Arc;

use dioxus::prelude::*;
use image::RgbaImage;
use tsumugi_core::actions::Action;
use tsumugi_core::annotation::{
    Color, Drawing, SavedEdit, Shape, Size, Slot, Tool, Viewport, Width,
};
use tsumugi_core::attach::{Input, is_picture};
use tsumugi_core::content::Tab;
use tsumugi_core::msg::Msg;
use tsumugi_core::tree::Place;
use tsumugi_model::EnvironmentId;

use crate::bridge::AppCtx;
use crate::prompts::Op;
use crate::shell::Ui;

pub(crate) use staging::{keep_or_stage, kept_image, local_source, send_paths, stage_file};
pub(crate) use view::Annotation;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Draft {
    Prompt(Option<Tab>),
    NewTask(EnvironmentId, String),
    Issue(Input, Place, Option<String>),
}

impl Draft {
    fn shown(app: AppCtx, input: Input) -> Option<Self> {
        let overlays = app.overlays.peek();
        match input {
            Input::Prompt => Some(Self::Prompt(app.active())),
            Input::NewTask => overlays
                .new_task
                .as_ref()
                .map(|task| Self::NewTask(task.environment.clone(), task.project.clone())),
            Input::LocalIssue | Input::IssueEdit => {
                let sheet = overlays.local_issues.as_ref()?;
                let available = match input {
                    Input::IssueEdit => sheet.editing.is_some(),
                    _ => sheet.selected.is_none(),
                };
                available.then(|| Self::Issue(input, sheet.place.clone(), sheet.editing.clone()))
            }
        }
    }

    fn environment(&self, app: AppCtx) -> EnvironmentId {
        match self {
            Self::Prompt(tab) => app.hosts.peek().environment_of(tab.as_ref()).clone(),
            Self::NewTask(environment, _) => environment.clone(),
            Self::Issue(_, place, _) => place.environment.clone(),
        }
    }
}

fn paths(app: AppCtx, input: Input) -> Vec<PathBuf> {
    match input {
        Input::Prompt => app.prompt.peek().images.clone(),
        Input::NewTask => app
            .overlays
            .peek()
            .new_task
            .as_ref()
            .map(|task| task.attached.clone())
            .unwrap_or_default(),
        Input::LocalIssue | Input::IssueEdit => app
            .overlays
            .peek()
            .local_issues
            .as_ref()
            .map(|sheet| {
                if input == Input::LocalIssue {
                    &sheet.attached
                } else {
                    &sheet.edit_attached
                }
                .clone()
            })
            .unwrap_or_default(),
    }
}

#[derive(Default)]
pub(crate) struct Session {
    serial: u64,
    editor: Option<Editor>,
}

struct Editor {
    id: u64,
    input: Input,
    draft: Draft,
    slot: Slot,
    image: Option<Source>,
    drawing: Drawing,
    active: Option<Shape>,
    viewport: Viewport,
    tool: Tool,
    color: Color,
    width: Width,
    note: Option<Note>,
    saving: bool,
    error: Option<String>,
}

struct Source {
    original: Arc<[u8]>,
    pixels: Arc<RgbaImage>,
    preview: Arc<str>,
}

impl Source {
    fn decode(original: Arc<[u8]>) -> Result<Self, String> {
        let pixels = render::decode(&original).map_err(|error| error.to_string())?;
        let png = render::png(&pixels).map_err(|error| error.to_string())?;
        let preview = tsumugi_term::picture::data_url("image/png", &png);
        Ok(Self {
            original,
            pixels: Arc::new(pixels),
            preview,
        })
    }

    fn size(&self) -> Size {
        render::size(&self.pixels)
    }
}

struct Note {
    index: usize,
    text: String,
}

impl Editor {
    fn commit_note(&mut self) {
        if let Some(note) = &self.note {
            self.drawing.set_note(note.index, note.text.clone());
        }
    }
}

pub(crate) fn open(ui: &Ui, input: Input, slot: Slot) {
    let (app, mut session) = (ui.app, ui.local.annotation);
    if (input == Input::Prompt && app.prompt.peek().is_sending())
        || session.peek().editor.is_some()
        || !is_picture(&slot.path)
        || paths(app, input).get(slot.index) != Some(&slot.path)
    {
        return;
    }
    let Some(draft) = Draft::shown(app, input) else {
        return;
    };
    let environment = draft.environment(app);
    let path = slot.path.clone();
    let saved = app.annotation_edits.peek().get(&path).cloned();
    let drawing = saved.as_ref().map(SavedEdit::drawing).unwrap_or_default();
    let id = {
        let mut state = session.write();
        state.serial += 1;
        let id = state.serial;
        state.editor = Some(Editor {
            id,
            input,
            draft,
            slot,
            drawing,
            image: None,
            active: None,
            viewport: Viewport::default(),
            tool: Tool::Pen,
            color: Color::Red,
            width: Width::Thin,
            note: None,
            saving: false,
            error: None,
        });
        id
    };
    app.dispatch(Msg::AnnotationOpen(true));
    spawn(async move {
        let bytes = match saved {
            Some(saved) => Ok(saved.original().clone()),
            None => staging::attachment_bytes(app, &environment, &path).await,
        };
        let loaded = match bytes {
            Ok(bytes) => tokio::task::spawn_blocking(move || Source::decode(bytes))
                .await
                .map_err(|error| error.to_string())
                .and_then(|image| image),
            Err(error) => Err(error),
        };
        if let Some(editor) = session.write().editor.as_mut().filter(|ed| ed.id == id) {
            match loaded {
                Ok(image) => editor.image = Some(image),
                Err(error) => {
                    editor.error = Some(format!("Cannot open the attached image: {error}"))
                }
            }
        }
    });
}

fn close(ui: &Ui) {
    let mut session = ui.local.annotation;
    session.write().editor = None;
    ui.app.dispatch(Msg::AnnotationOpen(false));
}

pub(crate) fn action(ui: &Ui, action: Action) {
    let mut session = ui.local.annotation;
    match action {
        Action::AnnotationSave => save(ui),
        Action::AnnotationCancel => {
            if session
                .peek()
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.saving)
            {
                close(ui);
            }
        }
        Action::AnnotationUndo | Action::AnnotationRedo => {
            if let Some(editor) = session.write().editor.as_mut().filter(|ed| !ed.saving) {
                editor.commit_note();
                editor.note = None;
                editor.active = None;
                if action == Action::AnnotationUndo {
                    editor.drawing.undo();
                } else {
                    editor.drawing.redo();
                }
            }
        }
        _ => {}
    }
}

fn save(ui: &Ui) {
    let app = ui.app;
    let mut session = ui.local.annotation;
    let (id, input, draft, slot, pixels, saved) = {
        let mut state = session.write();
        let Some(editor) = state.editor.as_mut().filter(|ed| !ed.saving) else {
            return;
        };
        editor.commit_note();
        let Some(source) = &editor.image else {
            return;
        };
        editor.saving = true;
        editor.error = None;
        (
            editor.id,
            editor.input,
            editor.draft.clone(),
            editor.slot.clone(),
            source.pixels.clone(),
            SavedEdit::new(source.original.clone(), &editor.drawing),
        )
    };
    let ui = ui.clone();
    spawn(async move {
        let environment = draft.environment(app);
        let result = async {
            let drawing = saved.drawing();
            let png = tokio::task::spawn_blocking(move || {
                render::flatten(&pixels, drawing.shapes(), render::fonts())
            })
            .await
            .map_err(|error| error.to_string())??;
            let replacement = staging::save_png(app, &environment, input, png).await?;
            let ok = match draft {
                Draft::Prompt(tab) => {
                    let (done, answer) = tokio::sync::oneshot::channel();
                    ui.consoles
                        .prompts
                        .send(Op::ReplaceImage(
                            tab,
                            slot.clone(),
                            replacement.clone(),
                            done,
                        ))
                        .is_ok()
                        && answer.await.unwrap_or(false)
                }
                _ if Draft::shown(app, input) == Some(draft)
                    && paths(app, input).get(slot.index) == Some(&slot.path) =>
                {
                    app.dispatch(Msg::AnnotationReplace {
                        input,
                        slot: slot.clone(),
                        path: replacement.clone(),
                    });
                    true
                }
                _ => false,
            };
            if !ok {
                return Err("The draft attachment changed while the image was being saved".into());
            }
            let mut edits = app.annotation_edits;
            edits.write().remove(&slot.path);
            edits.write().insert(replacement, saved);
            Ok::<_, String>(())
        }
        .await;
        match result {
            Ok(()) => close(&ui),
            Err(error) => {
                if let Some(ed) = session.write().editor.as_mut().filter(|ed| ed.id == id) {
                    ed.saving = false;
                    ed.error = Some(format!("Cannot save the edited image: {error}"));
                }
            }
        }
    });
}

pub(crate) fn forget(app: AppCtx, images: &[PathBuf]) {
    let mut edits = app.annotation_edits;
    let mut edits = edits.write();
    for path in images {
        edits.remove(path);
    }
}

pub(crate) async fn thumb(
    app: AppCtx,
    environment: &EnvironmentId,
    path: PathBuf,
) -> Option<Arc<str>> {
    if let Some(local) = local_source(&path) {
        return tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(local).ok()?;
            let image = image::load_from_memory(&bytes)
                .ok()?
                .thumbnail(180, 120)
                .into_rgba8();
            let png = render::png(&image).ok()?;
            Some(tsumugi_term::picture::data_url("image/png", &png))
        })
        .await
        .ok()
        .flatten();
    }
    use tsumugi_protocol::{Answer, Ask};
    match app
        .ask_in(environment, Ask::Picture { path, whole: false })
        .await
    {
        Answer::Picture { url } => url.map(Arc::from),
        _ => None,
    }
}
