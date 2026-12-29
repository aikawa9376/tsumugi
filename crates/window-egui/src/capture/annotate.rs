//! An image annotation editor for a prompt or form attachment
//! (`Holder::Annotation`, `Effect::Annotation`).
use crate::{client::State, forms::parts, sidebar::Draw, theme};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Id, Key, PointerButton, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use image::RgbaImage;
use resvg::{tiny_skia, usvg};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
};
use tsumugi_core::{
    actions::Action,
    annotation::{
        Color, Drawing, NOTE_LIMIT, Point, SavedEdit, Shape, Size, Slot, Tool, Viewport, Width,
        pin_at, svg_marks,
    },
    attach::{Input, attached, is_picture},
    content::Tab,
    msg::Msg,
    overlay::{Holder, action_over},
    tree::Place,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::annotation as render;

/// Cap the rasterized preview overlay of committed marks so drawing stays fast
/// on 4K captures; final export always flattens at original pixel resolution.
const MAX_MARKS_PREVIEW: u32 = 1600;

#[derive(Clone)]
struct PendingOpen {
    input: Input,
    slot: Slot,
}

fn open_id() -> Id {
    Id::unique("annotation-open-request")
}

/// Requests opening the annotation editor for an attached picture tile.
pub fn request(ctx: &egui::Context, input: Input, slot: Slot) {
    ctx.data_mut(|d| d.insert_temp(open_id(), PendingOpen { input, slot }));
    ctx.request_repaint();
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Draft {
    Prompt(Option<Tab>),
    NewTask(EnvironmentId, String),
    Issue(Input, Place, Option<String>),
}

impl Draft {
    fn shown(state: &State, input: Input) -> Option<Self> {
        let overlays = &state.view.overlays;
        match input {
            Input::Prompt => Some(Self::Prompt(state.view.content.active().cloned())),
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

    fn environment(&self, state: &State) -> EnvironmentId {
        match self {
            Self::Prompt(tab) => state.view.hosts.environment_of(tab.as_ref()).clone(),
            Self::NewTask(environment, _) => environment.clone(),
            Self::Issue(_, place, _) => place.environment.clone(),
        }
    }
}

fn paths(state: &State, input: Input) -> Vec<PathBuf> {
    match input {
        Input::Prompt => state.editors.images(state.view.content.active()),
        Input::NewTask | Input::LocalIssue | Input::IssueEdit => {
            attached(&state.view, input).to_vec()
        }
    }
}

struct Source {
    original: Arc<[u8]>,
    pixels: Arc<RgbaImage>,
    texture: Option<TextureHandle>,
}

impl Source {
    fn decode(original: Arc<[u8]>) -> Result<Self, String> {
        let pixels = render::decode(&original).map_err(|error| error.to_string())?;
        Ok(Self {
            original,
            pixels: Arc::new(pixels),
            texture: None,
        })
    }

    fn size(&self) -> Size {
        render::size(&self.pixels)
    }
}

struct Note {
    index: usize,
    text: String,
    /// Not drawn yet: it takes the keys as it is.
    fresh: bool,
}

struct LiveStroke {
    tool: Tool,
    color: Color,
    width: Width,
    points: Vec<[f32; 2]>,
}

struct Editor {
    id: u64,
    input: Input,
    draft: Draft,
    slot: Slot,
    image: Option<Source>,
    drawing: Drawing,
    active: Option<Shape>,
    live: Option<LiveStroke>,
    viewport: Viewport,
    pan: Vec2,
    tool: Tool,
    color: Color,
    width: Width,
    note: Option<Note>,
    marks_rev: u64,
    cached_rev: u64,
    marks_texture: Option<TextureHandle>,
    saving: bool,
    error: Option<String>,
}

impl Editor {
    fn commit_note(&mut self) {
        if let Some(note) = &self.note {
            self.drawing.set_note(note.index, note.text.clone());
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    fn bump(&mut self) {
        self.marks_rev = self.marks_rev.wrapping_add(1);
    }

    fn reset_view(&mut self) {
        self.viewport.fit();
        self.pan = Vec2::ZERO;
    }
}

struct LoadDone {
    id: u64,
    result: Result<Source, String>,
}

struct SaveDone {
    id: u64,
    input: Input,
    draft: Draft,
    slot: Slot,
    saved: SavedEdit,
    result: Result<PathBuf, String>,
}

#[derive(Default)]
pub(super) struct Annotate {
    serial: u64,
    editor: Option<Editor>,
    edits: HashMap<PathBuf, SavedEdit>,
    loading: Option<mpsc::Receiver<LoadDone>>,
    saving: Option<mpsc::Receiver<SaveDone>>,
    editing_note: bool,
}

impl Annotate {
    pub(super) fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        if self.editing_note {
            let egui::Event::Key { key, modifiers, .. } = event else {
                return false;
            };
            let code = crate::input::key(*key, *modifiers);
            let action = action_over(&state.view.chrome.keymap, Holder::Annotation, &code);
            let intercept = matches!(
                action,
                Some(Action::AnnotationSave | Action::AnnotationCancel)
            );
            if *key != Key::Escape && !intercept {
                return false;
            }
        }
        crate::part::held(event, out)
    }

    pub(super) fn action(&mut self, state: &State, action: Action, out: &mut Vec<Msg>) {
        match action {
            Action::AnnotationSave => self.save(state),
            Action::AnnotationCancel => {
                if self.editor.as_ref().is_some_and(|ed| !ed.saving) {
                    self.close(out);
                }
            }
            Action::AnnotationUndo | Action::AnnotationRedo => {
                if let Some(editor) = self.editor.as_mut().filter(|ed| !ed.saving) {
                    editor.commit_note();
                    editor.note = None;
                    editor.active = None;
                    editor.live = None;
                    if action == Action::AnnotationUndo {
                        editor.drawing.undo();
                    } else {
                        editor.drawing.redo();
                    }
                    editor.bump();
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, out: &mut Vec<Msg>) {
        self.editor = None;
        self.loading = None;
        self.saving = None;
        self.editing_note = false;
        out.push(Msg::AnnotationOpen(false));
    }

    fn open(
        &mut self,
        state: &State,
        ctx: &egui::Context,
        input: Input,
        slot: Slot,
        out: &mut Vec<Msg>,
    ) {
        if (input == Input::Prompt && state.view.prompt.is_sending())
            || self.editor.is_some()
            || !is_picture(&slot.path)
            || paths(state, input).get(slot.index) != Some(&slot.path)
        {
            return;
        }
        let Some(draft) = Draft::shown(state, input) else {
            return;
        };
        let environment = draft.environment(state);
        let path = slot.path.clone();
        let saved = self.edits.get(&path).cloned();
        let drawing = saved.as_ref().map(SavedEdit::drawing).unwrap_or_default();
        self.serial += 1;
        let id = self.serial;
        self.editor = Some(Editor {
            id,
            input,
            draft,
            slot,
            image: None,
            drawing,
            active: None,
            live: None,
            viewport: Viewport::default(),
            pan: Vec2::ZERO,
            tool: Tool::Pen,
            color: Color::Red,
            width: Width::Thin,
            note: None,
            marks_rev: 1,
            cached_rev: 0,
            marks_texture: None,
            saving: false,
            error: None,
        });
        out.push(Msg::AnnotationOpen(true));

        let Some(runtime) = &state.runtime else {
            if let Some(ed) = self.editor.as_mut() {
                ed.error = Some("Background runtime unavailable".into());
            }
            return;
        };
        let local = state.view.hosts.is_local(&environment);
        let link = state.link_in(&environment).cloned();
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        let ctx = ctx.clone();
        runtime.spawn(async move {
            let bytes = match saved {
                Some(saved) => Ok(saved.original().clone()),
                None if local => {
                    tokio::task::spawn_blocking(move || std::fs::read(path).map(Arc::from))
                        .await
                        .map_err(|error| error.to_string())
                        .and_then(|res| res.map_err(|error| error.to_string()))
                }
                None => match link {
                    Some(link) => match link.ask(Ask::Picture { path, whole: true }).await {
                        Answer::Picture { url: Some(url) } => render::decode_data_url(&url),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                        _ => Err("The work machine could not read the attached image".into()),
                    },
                    None => Err("Host unavailable".into()),
                },
            };
            let result = match bytes {
                Ok(bytes) => tokio::task::spawn_blocking(move || Source::decode(bytes))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|image| image),
                Err(error) => Err(error),
            };
            let _ = tx.send(LoadDone { id, result });
            ctx.request_repaint();
        });
    }

    fn save(&mut self, state: &State) {
        let Some(editor) = self.editor.as_mut().filter(|ed| !ed.saving) else {
            return;
        };
        editor.commit_note();
        let Some(source) = &editor.image else {
            return;
        };
        let (Some(runtime), Some(ctx)) = (&state.runtime, state.context()) else {
            editor.error = Some("Host unavailable".into());
            return;
        };
        editor.saving = true;
        editor.error = None;
        let id = editor.id;
        let input = editor.input;
        let draft = editor.draft.clone();
        let slot = editor.slot.clone();
        let pixels = source.pixels.clone();
        let saved = SavedEdit::new(source.original.clone(), &editor.drawing);
        let environment = draft.environment(state);
        let local = state.view.hosts.is_local(&environment);
        let link = state.link_in(&environment).cloned();
        let (tx, rx) = mpsc::channel();
        self.saving = Some(rx);
        let ctx = ctx.clone();
        runtime.spawn(async move {
            let drawing = saved.drawing();
            let result = async {
                let png = tokio::task::spawn_blocking(move || {
                    render::flatten(&pixels, drawing.shapes(), render::fonts())
                })
                .await
                .map_err(|error| error.to_string())??;
                let Some(link) = link else {
                    return Err("Host unavailable".into());
                };
                let answer = if local {
                    let file = tokio::task::spawn_blocking(move || render::write_temp_png(&png))
                        .await
                        .map_err(|error| error.to_string())?
                        .map_err(|error| error.to_string())?;
                    let path = file.path().to_path_buf();
                    let ask = match input {
                        Input::Prompt => Ask::KeepImageFile { path },
                        _ => Ask::KeepAttachmentFile { path },
                    };
                    link.ask(ask).await
                } else {
                    let ask = render::remote_save_ask(input, &png)?;
                    link.ask(ask).await
                };
                match answer {
                    Answer::Kept { path } => Ok(path),
                    Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                    answer => Err(format!("The work host answered {answer:?}")),
                }
            }
            .await;
            let _ = tx.send(SaveDone {
                id,
                input,
                draft,
                slot,
                saved,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn receive(&mut self, state: &State, out: &mut Vec<Msg>) {
        if let Some(rx) = &self.loading
            && let Ok(done) = rx.try_recv()
        {
            self.loading = None;
            if let Some(editor) = self.editor.as_mut().filter(|ed| ed.id == done.id) {
                match done.result {
                    Ok(image) => editor.image = Some(image),
                    Err(error) => {
                        editor.error = Some(format!("Cannot open the attached image: {error}"))
                    }
                }
            }
        }
        if let Some(rx) = &self.saving
            && let Ok(done) = rx.try_recv()
        {
            self.saving = None;
            if self.editor.as_ref().is_none_or(|ed| ed.id != done.id) {
                return;
            }
            match done.result {
                Ok(replacement) => {
                    let ok = match &done.draft {
                        Draft::Prompt(tab) => {
                            if state.editors.replace_image(
                                tab.as_ref(),
                                &done.slot,
                                replacement.clone(),
                            ) {
                                if state.view.content.active() == tab.as_ref() {
                                    out.push(Msg::PromptImages(state.editors.images(tab.as_ref())));
                                }
                                true
                            } else {
                                false
                            }
                        }
                        _ if Draft::shown(state, done.input).as_ref() == Some(&done.draft)
                            && paths(state, done.input).get(done.slot.index)
                                == Some(&done.slot.path) =>
                        {
                            out.push(Msg::AnnotationReplace {
                                input: done.input,
                                slot: done.slot.clone(),
                                path: replacement.clone(),
                            });
                            true
                        }
                        _ => false,
                    };
                    if ok {
                        self.edits.remove(&done.slot.path);
                        self.edits.insert(replacement, done.saved);
                        self.close(out);
                    } else if let Some(ed) = self.editor.as_mut() {
                        ed.saving = false;
                        ed.error = Some(
                            "Cannot save the edited image: The draft attachment changed while the image was being saved".into(),
                        );
                    }
                }
                Err(error) => {
                    if let Some(ed) = self.editor.as_mut() {
                        ed.saving = false;
                        ed.error = Some(format!("Cannot save the edited image: {error}"));
                    }
                }
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        if let Some(req) = ctx.data_mut(|d| {
            let req = d.get_temp::<PendingOpen>(open_id());
            if req.is_some() {
                d.remove::<PendingOpen>(open_id());
            }
            req
        }) {
            self.open(draw.state, ctx, req.input, req.slot, draw.out);
        }
        self.receive(draw.state, draw.out);
        if !draw.state.view.overlays.annotation {
            self.editor = None;
            self.editing_note = false;
            return;
        }
        if self.editor.is_none() {
            return;
        }
        self.editing_note = false;
        let mut pending_action = None;
        let room = ctx.content_rect().size();
        let theme = draw.theme;
        let frame = egui::Frame::new()
            .fill(theme.var("--panel"))
            .stroke((1., theme.var("--line-strong")))
            .corner_radius(12.)
            .inner_margin(egui::Margin::symmetric(16, 14));
        let width = (room.x - 64.).clamp(480., 1160.);
        let height = (room.y - 64.).clamp(360., 820.);

        let modal = egui::Modal::new(Id::unique("annotation-editor"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_min_height(height);
                let Some(editor) = self.editor.as_mut() else {
                    return;
                };
                let editing = editor.image.is_some() && !editor.saving;
                let name = crate::conversation::tiles::name(&editor.slot.path);

                // Heading bar
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&name)
                            .font(theme::bold(16.))
                            .color(theme.var("--text")),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save_label = if editor.saving {
                            "Saving…"
                        } else {
                            "Save image"
                        };
                        if parts::button(ui, theme, parts::Weight::Primary, save_label, editing) {
                            pending_action = Some(Action::AnnotationSave);
                        }
                        if parts::button(ui, theme, parts::Weight::Plain, "Cancel", !editor.saving)
                        {
                            pending_action = Some(Action::AnnotationCancel);
                        }
                    });
                });
                ui.add_space(6.);

                // Toolbar
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6., 6.);
                    for (tool, title) in [
                        (Tool::Pen, "Pen"),
                        (Tool::Rectangle, "Rectangle"),
                        (Tool::Arrow, "Arrow"),
                        (Tool::Pin, "Pin"),
                        (Tool::Pan, "Pan"),
                    ] {
                        if tool_button(ui, theme, title, editor.tool == tool, editing) {
                            editor.commit_note();
                            editor.note = None;
                            editor.tool = tool;
                            editor.active = None;
                            editor.live = None;
                        }
                    }
                    ui.separator();
                    for (color, title) in [
                        (Color::Red, "Red"),
                        (Color::Yellow, "Yellow"),
                        (Color::Blue, "Blue"),
                    ] {
                        if color_button(ui, theme, color, title, editor.color == color, editing) {
                            editor.color = color;
                        }
                    }
                    ui.separator();
                    for (w, title) in [(Width::Thin, "Thin"), (Width::Thick, "Thick")] {
                        if tool_button(ui, theme, title, editor.width == w, editing) {
                            editor.width = w;
                        }
                    }
                    ui.separator();
                    if parts::button(
                        ui,
                        theme,
                        parts::Weight::Plain,
                        "Undo",
                        editing && editor.drawing.can_undo(),
                    ) {
                        pending_action = Some(Action::AnnotationUndo);
                    }
                    if parts::button(
                        ui,
                        theme,
                        parts::Weight::Plain,
                        "Redo",
                        editing && editor.drawing.can_redo(),
                    ) {
                        pending_action = Some(Action::AnnotationRedo);
                    }
                    if parts::button(
                        ui,
                        theme,
                        parts::Weight::Plain,
                        "Clear",
                        editing && !editor.drawing.shapes().is_empty(),
                    ) {
                        editor.commit_note();
                        editor.note = None;
                        editor.active = None;
                        editor.live = None;
                        editor.drawing.clear();
                        editor.bump();
                    }
                    ui.separator();
                    let zoom_out = small_button(ui, theme, "−", "Zoom out", editing);
                    if zoom_out {
                        editor.viewport.zoom(-1);
                    }
                    let pct = format!("{}%", editor.viewport.percent());
                    if small_button(ui, theme, &pct, "Fit image", editing) {
                        editor.reset_view();
                    }
                    if small_button(ui, theme, "+", "Zoom in", editing) {
                        editor.viewport.zoom(1);
                    }
                });

                // Pin note editor
                if editor.note.is_some() {
                    ui.add_space(6.);
                    let mut remove_pin = false;
                    let mut commit = false;
                    ui.horizontal(|ui| {
                        if let Some(note) = &mut editor.note {
                            let resp = ui.add_enabled(
                                editing,
                                TextEdit::singleline(&mut note.text)
                                    .id(Id::unique("annotation-pin-note"))
                                    .hint_text("Pin note (optional)")
                                    .char_limit(NOTE_LIMIT)
                                    .desired_width((width - 140.).max(160.)),
                            );
                            crate::a11y::field(&resp, "Pin note");
                            if std::mem::take(&mut note.fresh) {
                                resp.request_focus();
                            }
                            if resp.has_focus() {
                                self.editing_note = true;
                            }
                            if resp.lost_focus() || resp.changed() {
                                commit = true;
                            }
                        }
                        if parts::button(ui, theme, parts::Weight::Danger, "Remove pin", editing) {
                            remove_pin = true;
                        }
                    });
                    if remove_pin {
                        if let Some(note) = editor.note.take() {
                            editor.drawing.remove_pin(note.index);
                            editor.bump();
                        }
                    } else if commit {
                        editor.commit_note();
                    }
                }

                if let Some(error) = &editor.error {
                    ui.add_space(4.);
                    parts::failed(ui, theme, error);
                }

                ui.add_space(8.);
                let canvas_height = (ui.available_height()).max(220.);
                let (canvas_rect, canvas_resp) = ui.allocate_exact_size(
                    vec2(ui.available_width(), canvas_height),
                    Sense::click_and_drag(),
                );
                ui.painter().rect(
                    canvas_rect,
                    CornerRadius::same(8),
                    theme.var("--ground"),
                    (1., theme.var("--line")),
                    StrokeKind::Inside,
                );

                if editor.image.is_none() {
                    if editor.error.is_none() {
                        ui.painter().text(
                            canvas_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "Opening image…",
                            egui::FontId::proportional(14.),
                            theme.var("--text-2"),
                        );
                    }
                    return;
                }

                // Ensure base texture and marks overlay texture are up to date.
                let img_size = {
                    let source = editor.image.as_mut().unwrap();
                    let size = source.size();
                    source.texture.get_or_insert_with(|| {
                        let image = ColorImage::from_rgba_unmultiplied(
                            [size.width as usize, size.height as usize],
                            source.pixels.as_raw(),
                        );
                        ctx.load_texture(
                            format!("annotation-source-{}", editor.id),
                            image,
                            TextureOptions::LINEAR,
                        )
                    });
                    size
                };
                if editor.marks_rev != editor.cached_rev {
                    editor.marks_texture =
                        rasterize_marks(ctx, editor.id, editor.drawing.shapes(), img_size);
                    editor.cached_rev = editor.marks_rev;
                }

                // Scroll wheel zoom while pointer is over the canvas.
                if editing && canvas_resp.hovered() {
                    // One step for each turn of the wheel, however smoothly
                    // egui spreads it over frames.
                    let turned: f32 = ui.input(|i| {
                        i.events
                            .iter()
                            .map(|event| match event {
                                egui::Event::MouseWheel { delta, .. } => delta.y,
                                _ => 0.,
                            })
                            .sum()
                    });
                    if turned != 0. {
                        editor.viewport.zoom(if turned > 0. { 1 } else { -1 });
                    }
                }

                let zoom = editor.viewport.percent() as f32 / 100.;
                let img_rect = image_rect(canvas_rect.shrink(8.), img_size, zoom, editor.pan);
                let painter = ui.painter().with_clip_rect(canvas_rect.shrink(1.));
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                if let Some(tex) = editor.image.as_ref().and_then(|s| s.texture.as_ref()) {
                    painter.image(tex.id(), img_rect, uv, Color32::WHITE);
                }
                if let Some(marks) = &editor.marks_texture {
                    painter.image(marks.id(), img_rect, uv, Color32::WHITE);
                }
                if let Some(live) = &editor.live {
                    paint_live(&painter, live, img_rect, img_size);
                }

                // Canvas pointer handling
                if !editing {
                    return;
                }
                if canvas_resp.dragged_by(PointerButton::Middle)
                    || (editor.tool == Tool::Pan && canvas_resp.dragged_by(PointerButton::Primary))
                {
                    let delta = canvas_resp.drag_delta();
                    editor.pan += delta;
                    editor.viewport.pan(f64::from(delta.x), f64::from(delta.y));
                    return;
                }

                match editor.tool {
                    Tool::Pan => {}
                    Tool::Pin => {
                        if canvas_resp.clicked_by(PointerButton::Primary)
                            && let Some(pos) = canvas_resp.interact_pointer_pos()
                            && img_rect.contains(pos)
                        {
                            let unit = screen_to_unit(img_rect, pos);
                            let point = Point::new(f64::from(unit[0]), f64::from(unit[1]));
                            editor.commit_note();
                            editor.note = None;
                            let index = pin_at(editor.drawing.shapes(), img_size, point)
                                .unwrap_or_else(|| {
                                    let index = editor.drawing.shapes().len();
                                    editor.drawing.add(Shape::pin(point, editor.color));
                                    editor.bump();
                                    index
                                });
                            let text = editor.drawing.shapes()[index]
                                .note()
                                .unwrap_or_default()
                                .to_owned();
                            editor.note = Some(Note {
                                index,
                                text,
                                fresh: true,
                            });
                        }
                    }
                    tool => {
                        // From where it was pressed: a drag is known as one a little later.
                        if canvas_resp.drag_started_by(PointerButton::Primary)
                            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
                            && img_rect.contains(pos)
                        {
                            let unit = screen_to_unit(img_rect, pos);
                            let point = Point::new(f64::from(unit[0]), f64::from(unit[1]));
                            editor.commit_note();
                            editor.note = None;
                            editor.active = Some(Shape::stroke(
                                tool,
                                point,
                                point,
                                editor.color,
                                editor.width,
                            ));
                            editor.live = Some(LiveStroke {
                                tool,
                                color: editor.color,
                                width: editor.width,
                                points: vec![unit, unit],
                            });
                        } else if canvas_resp.dragged_by(PointerButton::Primary)
                            && let Some(pos) = canvas_resp.interact_pointer_pos()
                        {
                            let unit = screen_to_unit(img_rect, pos);
                            let point = Point::new(f64::from(unit[0]), f64::from(unit[1]));
                            if let Some(stroke) = &mut editor.active {
                                stroke.extend(point);
                            }
                            if let Some(live) = &mut editor.live {
                                match live.tool {
                                    Tool::Pen => {
                                        if live.points.last() != Some(&unit) {
                                            live.points.push(unit);
                                        }
                                    }
                                    _ => {
                                        if live.points.len() >= 2 {
                                            live.points[1] = unit;
                                        }
                                    }
                                }
                            }
                        } else if canvas_resp.drag_stopped_by(PointerButton::Primary) {
                            let pos = canvas_resp
                                .interact_pointer_pos()
                                .or_else(|| ctx.pointer_latest_pos());
                            if let Some(mut stroke) = editor.active.take() {
                                if let Some(pos) = pos {
                                    let unit = screen_to_unit(img_rect, pos);
                                    stroke
                                        .extend(Point::new(f64::from(unit[0]), f64::from(unit[1])));
                                }
                                editor.drawing.add(stroke);
                                editor.bump();
                            }
                            editor.live = None;
                        }
                    }
                }
            });
        crate::a11y::dialog(&modal.response, "Annotate image");
        if modal.should_close() && pending_action.is_none() {
            pending_action = Some(Action::AnnotationCancel);
        }
        if let Some(action) = pending_action {
            self.action(draw.state, action, draw.out);
        }
    }
}

fn tool_button(
    ui: &mut Ui,
    theme: &theme::Theme,
    label: &str,
    selected: bool,
    enabled: bool,
) -> bool {
    let (ink, fill) = if selected {
        (theme.var("--on-accent"), theme.accent)
    } else {
        (theme.var("--text"), theme.var("--raised"))
    };
    let button = egui::Button::new(RichText::new(label).size(12.).color(ink))
        .fill(fill)
        .corner_radius(6.)
        .min_size(vec2(0., 26.));
    let resp = ui.add_enabled(enabled, button);
    crate::a11y::toggle(&resp, selected, label);
    resp.clicked()
}

fn small_button(
    ui: &mut Ui,
    theme: &theme::Theme,
    label: &str,
    a11y_label: &str,
    enabled: bool,
) -> bool {
    let button = egui::Button::new(RichText::new(label).size(12.).color(theme.var("--text")))
        .fill(theme.var("--raised"))
        .corner_radius(6.)
        .min_size(vec2(28., 26.));
    let resp = ui.add_enabled(enabled, button);
    crate::a11y::button(&resp, a11y_label);
    resp.on_hover_text(a11y_label).clicked()
}

fn color_button(
    ui: &mut Ui,
    theme: &theme::Theme,
    color: Color,
    title: &str,
    selected: bool,
    enabled: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(26., 26.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    crate::a11y::toggle(&resp, selected, title);
    let ring = if selected {
        (2., theme.accent)
    } else {
        (1., theme.var("--line-strong"))
    };
    ui.painter()
        .rect(rect, 6., theme.var("--raised"), ring, StrokeKind::Inside);
    ui.painter()
        .circle_filled(rect.center(), 7., color32(color));
    resp.on_hover_text(title).clicked()
}

fn color32(color: Color) -> Color32 {
    match color {
        Color::Red => Color32::from_rgb(0xe8, 0x33, 0x37),
        Color::Yellow => Color32::from_rgb(0xff, 0xcc, 0x27),
        Color::Blue => Color32::from_rgb(0x26, 0x84, 0xff),
    }
}

fn preview_dimensions(size: Size) -> (u32, u32) {
    let longer = size.width.max(size.height);
    if longer == 0 {
        return (1, 1);
    }
    if longer <= MAX_MARKS_PREVIEW {
        return (size.width.max(1), size.height.max(1));
    }
    let scale = f64::from(MAX_MARKS_PREVIEW) / f64::from(longer);
    (
        (f64::from(size.width) * scale).round().max(1.) as u32,
        (f64::from(size.height) * scale).round().max(1.) as u32,
    )
}

fn rasterize_marks(
    ctx: &egui::Context,
    id: u64,
    shapes: &[Shape],
    size: Size,
) -> Option<TextureHandle> {
    if shapes.is_empty() || size.width == 0 || size.height == 0 {
        return None;
    }
    let marks = svg_marks(shapes, None, size);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}">{marks}</svg>"#,
        size.width, size.height
    );
    let options = usvg::Options {
        fontdb: render::fonts(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &options).ok()?;
    let (pw, ph) = preview_dimensions(size);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    let sx = pw as f32 / size.width as f32;
    let sy = ph as f32 / size.height as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    let image = ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], &pixmap.take());
    Some(ctx.load_texture(
        format!("annotation-marks-{id}"),
        image,
        TextureOptions::LINEAR,
    ))
}

fn image_rect(room: Rect, size: Size, zoom: f32, pan: Vec2) -> Rect {
    let (w, h) = (size.width as f32, size.height as f32);
    if w <= 0. || h <= 0. || room.width() <= 0. || room.height() <= 0. {
        return Rect::NOTHING;
    }
    let fit = (room.width() / w).min(room.height() / h);
    let drawn = vec2(w * fit * zoom, h * fit * zoom);
    Rect::from_center_size(room.center() + pan, drawn)
}

fn screen_to_unit(img_rect: Rect, pos: Pos2) -> [f32; 2] {
    if img_rect.width() <= 0. || img_rect.height() <= 0. {
        return [0., 0.];
    }
    [
        ((pos.x - img_rect.left()) / img_rect.width()).clamp(0., 1.),
        ((pos.y - img_rect.top()) / img_rect.height()).clamp(0., 1.),
    ]
}

fn unit_to_screen(img_rect: Rect, unit: [f32; 2]) -> Pos2 {
    pos2(
        img_rect.left() + unit[0] * img_rect.width(),
        img_rect.top() + unit[1] * img_rect.height(),
    )
}

fn paint_live(painter: &egui::Painter, live: &LiveStroke, img_rect: Rect, size: Size) {
    if live.points.is_empty() || size.width == 0 {
        return;
    }
    let scale = img_rect.width() / size.width as f32;
    let longer = size.width.max(size.height) as f32;
    let stroke_img = match live.width {
        Width::Thin => (longer * 0.004).max(1.5),
        Width::Thick => (longer * 0.01).max(3.0),
    };
    let width = (stroke_img * scale).max(1.);
    let color = color32(live.color);
    let stroke = Stroke::new(width, color);
    match live.tool {
        Tool::Pen => {
            if live.points.len() == 1 || live.points.iter().all(|p| *p == live.points[0]) {
                painter.circle_filled(unit_to_screen(img_rect, live.points[0]), width * 0.5, color);
            } else {
                let pts: Vec<Pos2> = live
                    .points
                    .iter()
                    .map(|p| unit_to_screen(img_rect, *p))
                    .collect();
                painter.line(pts, stroke);
            }
        }
        Tool::Rectangle => {
            if live.points.len() >= 2 {
                let a = unit_to_screen(img_rect, live.points[0]);
                let b = unit_to_screen(img_rect, live.points[1]);
                painter.rect_stroke(Rect::from_two_pos(a, b), 0., stroke, StrokeKind::Middle);
            }
        }
        Tool::Arrow => {
            if live.points.len() >= 2 {
                let a = unit_to_screen(img_rect, live.points[0]);
                let b = unit_to_screen(img_rect, live.points[1]);
                let delta = b - a;
                let distance = delta.length();
                if distance > 0. {
                    painter.line_segment([a, b], stroke);
                    let head = (width * 4.).max(longer * 0.025 * scale).min(distance * 0.7);
                    let u = delta / distance;
                    let base = b - u * head;
                    let side = vec2(-u.y, u.x) * (head * 0.5);
                    painter.line_segment([base + side, b], stroke);
                    painter.line_segment([base - side, b], stroke);
                }
            }
        }
        Tool::Pin | Tool::Pan => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_dimensions_caps_large_images_while_keeping_aspect() {
        assert_eq!(
            preview_dimensions(Size {
                width: 800,
                height: 600
            }),
            (800, 600)
        );
        assert_eq!(
            preview_dimensions(Size {
                width: 3200,
                height: 1600
            }),
            (1600, 800)
        );
    }

    #[test]
    fn screen_to_unit_maps_and_clamps_coordinates() {
        let rect = Rect::from_min_size(pos2(20., 40.), vec2(200., 100.));
        assert_eq!(screen_to_unit(rect, pos2(120., 90.)), [0.5, 0.5]);
        assert_eq!(screen_to_unit(rect, pos2(0., 500.)), [0.0, 1.0]);
    }

    #[test]
    fn image_rect_scales_and_pans_around_canvas_center() {
        let room = Rect::from_min_size(pos2(0., 0.), vec2(400., 200.));
        let fitted = image_rect(
            room,
            Size {
                width: 200,
                height: 200,
            },
            1.5,
            vec2(10., -5.),
        );
        assert!((fitted.width() - 300.).abs() < 1e-3);
        assert!((fitted.height() - 300.).abs() < 1e-3);
        assert_eq!(fitted.center(), pos2(210., 95.));
    }
}
