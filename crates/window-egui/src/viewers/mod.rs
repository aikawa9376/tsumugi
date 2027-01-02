//! Local documents, host pictures, SVG/PDF/CSV/Notebook/Video previews, and
//! Actions logs, with in-file find, line numbers, go-to-line, and copy.
use crate::forms::parts;
use crate::markdown::Colouring;
use crate::theme::ScrollExt;
use crate::{
    a11y, client::State, pane_router, part::Part, review::Actions, sidebar::Draw, syntax, theme,
};
use eframe::egui::{
    self, Color32, FontId, RichText, ScrollArea, Sense, TextureHandle, Ui, Vec2, vec2,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, mpsc},
};
use tsumugi_core::{
    actions::Action,
    content::{Tab, WindowId},
    details::Source,
    diff_view::Way,
    effect::Effect,
    msg::Msg,
    overlay::Holder,
    state::ViewState,
    viewers::{Diff, ViewerAction as V, Zoom},
};
use tsumugi_model::github::{Log, Write};
use tsumugi_protocol::{Answer, Ask};

pub(crate) const EXTRA_VIEWERS: &[&str] = &["csv", "ipynb"];

mod formats;
mod markdown;
mod site;

#[cfg(target_os = "linux")]
thread_local! {
    static PREVIEWS: std::cell::RefCell<HashMap<(WindowId,Tab),crate::browser::preview::Preview>>=Default::default();
}

#[cfg(any(test, target_os = "linux"))]
fn embedded(format: Format, raw: bool, failed: bool) -> bool {
    !failed && !raw && matches!(format, Format::Movie | Format::Html)
}

fn source_lines(format: Format, raw: bool, preview: bool) -> bool {
    raw || format == Format::Plain || (format == Format::Html && !preview)
}

#[cfg(test)]
mod tests;

use formats::{CellKind, CellOutput, Format};

// The renderer's own tests live in the desktop crate.
#[cfg(all(any(target_os = "linux", target_os = "macos"), not(test)))]
mod pdf;

#[derive(Default)]
struct Stage {
    actions: Actions,
    light: Option<(Tab, Page)>,
}
pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
impl Part for Stage {
    #[cfg(target_os = "linux")]
    fn work(&mut self, _: &egui::Context, draw: &mut Draw<'_>) {
        let windows = &draw.state.view.content.windows;
        PREVIEWS
            .with_borrow_mut(|pages| pages.retain(|(id, tab), _| windows.shows(*id) == Some(tab)));
    }

    fn draws(&self, _: &ViewState, holder: Holder) -> bool {
        holder == Holder::Lightbox
    }
    fn effect(&mut self, state: &State, e: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match e {
            Effect::Viewer { window, action, .. } => {
                let Some(tab @ (Tab::Viewer(..) | Tab::CheckLog { .. } | Tab::Drawn { .. })) =
                    state.view.content.windows.shows(window)
                else {
                    return Some(e);
                };
                self.actions.push(window, tab, action);
            }
            Effect::Lightbox(tab) => out.push(Msg::LightboxOpen(tab)),
            other => return Some(other),
        }
        None
    }
    fn side(&mut self, ui: &mut Ui, _: &mut Draw<'_>) {
        self.actions.publish(ui)
    }
    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        let Some(light) = &draw.state.view.overlays.lightbox else {
            self.light = None;
            return;
        };
        let tab = light.shown();
        if self.light.as_ref().is_none_or(|(t, _)| t != tab) {
            self.light = Some((tab.clone(), Page::new()))
        }
        let Some((_, page)) = &mut self.light else {
            return;
        };
        let room = ctx.content_rect().size() * 0.85;
        let modal = parts::modal(draw.theme, "lightbox")
            .frame(parts::modal_frame(draw.theme).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(room.x);
                ui.horizontal(|ui| {
                    ui.label(format!("{} / {}", light.at + 1, light.images.len()));
                    for (label, name, action) in [
                        ("Previous", "Previous image", Action::LightboxPrev),
                        ("Next", "Next image", Action::LightboxNext),
                        ("−", "Zoom out", Action::LightboxZoomOut),
                        ("Fit", "Fit image", Action::LightboxZoomFit),
                        ("+", "Zoom in", Action::LightboxZoomIn),
                        ("Close", "Close lightbox", Action::LightboxClose),
                    ] {
                        let btn = parts::compact(ui, draw.theme, label, true);
                        a11y::button(&btn, name);
                        if btn.clicked() {
                            draw.out.push(Msg::LightboxAction(action))
                        }
                    }
                });
                page.load(ui, draw.state, tab);
                page.play(ui.ctx());
                let (rect, r) = ui
                    .allocate_exact_size(egui::vec2(room.x, (room.y - 48.).max(1.)), Sense::drag());
                if r.hovered() {
                    let delta = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|event| match event {
                                egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                                _ => None,
                            })
                            .sum()
                    });
                    if let Some(action) = wheel_zoom(delta) {
                        draw.out.push(Msg::LightboxAction(action));
                    }
                }
                if r.dragged() {
                    let d = r.drag_delta() / rect.size();
                    draw.out.push(Msg::LightboxPan {
                        dx: d.x.into(),
                        dy: d.y.into(),
                    })
                }
                if let Some(texture) = &page.picture {
                    let size = fit(texture.resolution_vec2(), rect.size(), light.zoom);
                    let center = rect.center()
                        + rect.size() * egui::vec2(light.pan.0 as f32, light.pan.1 as f32);
                    ui.painter_at(rect).image(
                        texture.id(),
                        egui::Rect::from_center_size(center, size),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else if let Some(e) = &page.error {
                    ui.label(e);
                } else {
                    ui.spinner();
                }
            });
        a11y::dialog(&modal.response, "Image viewer");
        if modal.should_close() {
            draw.out.push(Msg::LightboxAction(Action::LightboxClose))
        }
    }
}

/// How long a video is in seconds, and its size.
type Clip = (Option<f64>, Option<(u32, u32)>);

enum Document {
    Text(String),
    Markdown(String, crate::markdown::Doc),
    Svg {
        /// The size it says it is.
        size: Vec2,
        image: egui::ColorImage,
        source: String,
    },
    Csv {
        text: String,
        rows: Vec<Vec<String>>,
    },
    Notebook {
        text: String,
        notebook: formats::Notebook,
    },
    Video(formats::VideoInfo),
    Image(Vec<Frame>, usize),
    Log(String, Option<usize>, bool),
}
/// The largest source that is coloured.
const COLOURED: usize = 256 << 10;

/// What the source of `tab` is written in, where its lines are coloured.
fn source_language(tab: &Tab, text: &str) -> Option<String> {
    let Tab::Viewer(_, path) = tab else {
        return None;
    };
    if text.len() > COLOURED {
        return None;
    }
    match Format::of(path) {
        Format::Notebook => Some("json".into()),
        Format::Csv(_) => None,
        _ if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("log")) =>
        {
            None
        }
        _ => syntax::of_path(path),
    }
}

/// A picture, and how long it stands before the next where there are several.
type Frame = (egui::ColorImage, std::time::Duration);
/// How much the frames of one moving picture may take.
const MOVING: usize = 160 << 20;
type Read = Result<Document, String>;

struct Page {
    waiting: Option<mpsc::Receiver<Read>>,
    picture: Option<TextureHandle>,
    /// The size an SVG says it is: it is not drawn larger to fill the room.
    drawing: Option<Vec2>,
    frames: Vec<Frame>,
    /// The frame shown, since when, and whether it was stopped there.
    frame: usize,
    since: Option<std::time::Instant>,
    still: bool,
    error: Option<String>,
    /// Shared with the thread that colours it.
    text: Option<Arc<str>>,
    /// The colours of the source lines, which may still be of an older rev.
    colours: syntax::Lines,
    /// The `syntax::rev()` colours were last asked for with.
    coloured: Option<u64>,
    colouring: Option<mpsc::Receiver<syntax::Lines>>,
    markdown: Option<crate::markdown::Doc>,
    lines: Vec<std::ops::Range<usize>>,
    csv_rows: Option<Vec<Vec<String>>>,
    notebook: Option<formats::Notebook>,
    notebook_textures: HashMap<(usize, usize), TextureHandle>,
    video: Option<Clip>,
    start: Option<Option<usize>>,
    log_cut: bool,
    zoom: Zoom,
    page: usize,
    pages: usize,
    pdf_rendered_width: u32,
    preview_failed: bool,
    raw_mode: bool,
    show_lines: bool,
    selected_line: Option<usize>,
    pending_scroll_line: Option<usize>,
    search_open: bool,
    search_query: String,
    search_cached_query: String,
    search_matches: Vec<usize>,
    search_cursor: usize,
    goto_open: bool,
    goto_input: String,
    page_input: String,
}

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    fn new() -> Self {
        Self {
            waiting: None,
            picture: None,
            frames: Vec::new(),
            frame: 0,
            since: None,
            still: false,
            error: None,
            text: None,
            colours: Vec::new(),
            coloured: None,
            colouring: None,
            markdown: None,
            lines: Vec::new(),
            csv_rows: None,
            notebook: None,
            notebook_textures: HashMap::new(),
            video: None,
            start: None,
            log_cut: false,
            zoom: Zoom::default(),
            page: 0,
            pages: 0,
            pdf_rendered_width: 0,
            drawing: None,
            preview_failed: !cfg!(target_os = "linux"),
            raw_mode: false,
            show_lines: true,
            selected_line: None,
            pending_scroll_line: None,
            search_open: false,
            search_query: String::new(),
            search_cached_query: String::new(),
            search_matches: Vec::new(),
            search_cursor: 0,
            goto_open: false,
            goto_input: String::new(),
            page_input: "1".into(),
        }
    }

    /// Asks for the colours of the source where those held were asked for
    /// with another rev, one request at a time; the old ones stay until the
    /// new come.
    fn colour(
        &mut self,
        tab: &Tab,
        rev: u64,
        ctx: &egui::Context,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>),
    ) {
        if let Some(rx) = &self.colouring {
            match rx.try_recv() {
                Ok(colours) => self.colours = colours,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
            self.colouring = None;
        }
        if self.coloured == Some(rev) {
            return;
        }
        let Some(text) = &self.text else {
            return;
        };
        self.coloured = Some(rev);
        let Some(language) = source_language(tab, text) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.colouring = Some(rx);
        let (text, ctx) = (Arc::clone(text), ctx.clone());
        spawn(Box::new(move || {
            let _ = tx.send(syntax::highlight(&text, &language));
            ctx.request_repaint();
        }));
    }

    fn update_search(&mut self) {
        if self.search_cached_query == self.search_query {
            return;
        }
        self.search_cached_query = self.search_query.clone();
        self.search_matches = match &self.text {
            Some(text) => formats::find_matches(text, &self.lines, &self.search_query),
            None => Vec::new(),
        };
        self.search_cursor = 0;
        if let Some(&line) = self.search_matches.first() {
            self.selected_line = Some(line);
            self.pending_scroll_line = Some(line);
        }
    }

    fn step_search(&mut self, way: Way) {
        self.update_search();
        if self.search_matches.is_empty() {
            return;
        }
        let n = self.search_matches.len();
        self.search_cursor = match way {
            Way::Next => (self.search_cursor + 1) % n,
            Way::Prev => (self.search_cursor + n - 1) % n,
        };
        let line = self.search_matches[self.search_cursor];
        self.selected_line = Some(line);
        self.pending_scroll_line = Some(line);
    }
}

fn wheel_zoom(delta: f32) -> Option<Action> {
    if delta > 0. {
        Some(Action::LightboxZoomIn)
    } else if delta < 0. {
        Some(Action::LightboxZoomOut)
    } else {
        None
    }
}

fn fit(size: Vec2, room: Vec2, zoom: Zoom) -> Vec2 {
    let scale = room / size;
    size * scale.x.min(scale.y).max(0.) * zoom.factor() as f32
}
fn markdown_size(zoom: Zoom) -> f32 {
    (15. * zoom.factor() as f32).clamp(9., 36.)
}
fn log_offset(error: Option<usize>, stride: f32, height: f32) -> f32 {
    error.map_or(f32::MAX, |at| (at as f32 * stride - height / 2.).max(0.))
}

fn viewer_scroll(offset: Option<f32>, mut scroll: f32) -> (ScrollArea, impl FnOnce(&mut Ui)) {
    let mut area = ScrollArea::both().auto_shrink([false, false]);
    if let Some(y) = offset {
        if y == f32::MAX {
            // An unbounded offset loses the row heights during layout. Apply
            // the jump after measurement, when egui can clamp it to the end.
            area = area.animated(false);
            scroll = -f32::MAX;
        } else {
            area = area.vertical_scroll_offset(y);
        }
    }
    (area, move |ui: &mut Ui| {
        if scroll != 0. {
            ui.scroll_with_delta(egui::vec2(0., scroll))
        }
    })
}

fn drawn_key() -> egui::Id {
    egui::Id::unique("console picture opened")
}

/// Holds the pixels of the console picture `id` as its program sent them,
/// for the viewer about to open it: the panel keeps only its small copy.
pub(crate) fn keep_drawn(ctx: &egui::Context, id: u64, url: Arc<str>) {
    ctx.data_mut(|d| d.insert_temp(drawn_key(), (id, url)));
}

fn picture(url: &str) -> Read {
    use base64::Engine;
    let (head, data) = url.split_once(',').ok_or("Cannot decode this picture")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "Cannot decode this picture")?;
    if head.contains("image/svg+xml") {
        let (img, _) = formats::render_svg(&bytes, 1600)?;
        return Ok(Document::Image(vec![(img, Default::default())], 1));
    }
    image(&bytes, 1)
}
fn image(bytes: &[u8], pages: usize) -> Read {
    if image::guess_format(bytes).is_ok_and(|f| f == image::ImageFormat::Gif)
        && let Some(frames) = moving(bytes)
    {
        return Ok(Document::Image(frames, pages));
    }
    let pixels = image::load_from_memory(bytes)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    Ok(Document::Image(
        vec![(shown(&pixels), Default::default())],
        pages,
    ))
}
fn shown(pixels: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )
}
/// The frames of a moving picture; none where it cannot be read, has one, or
/// takes too much.
fn moving(bytes: &[u8]) -> Option<Vec<Frame>> {
    use image::AnimationDecoder;
    let gif = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (mut frames, mut taken) = (Vec::new(), 0);
    for frame in gif.into_frames() {
        let frame = frame.ok()?;
        let delay = std::time::Duration::from(frame.delay());
        // As browsers do with a frame that says next to nothing.
        let delay = if delay.as_millis() < 20 {
            std::time::Duration::from_millis(100)
        } else {
            delay
        };
        taken += frame.buffer().as_raw().len();
        if taken > MOVING {
            return None;
        }
        frames.push((shown(frame.buffer()), delay));
    }
    (frames.len() > 1).then_some(frames)
}

fn local(path: &Path, page: usize, pdf_w: u32) -> Read {
    match Format::of(path) {
        Format::Pdf => {
            #[cfg(all(any(target_os = "linux", target_os = "macos"), not(test)))]
            {
                let pages = pdf::page_count(path).ok_or(if cfg!(target_os = "macos") {
                    "Cannot count PDF pages with PDFKit"
                } else {
                    "Cannot count PDF pages with Ghostscript"
                })?;
                let png = pdf::page_png(path, page, pdf_w).ok_or("Cannot render this PDF page")?;
                image(&png, pages)
            }
            #[cfg(not(all(any(target_os = "linux", target_os = "macos"), not(test))))]
            {
                let _ = (page, pdf_w);
                Err("PDF rendering is unavailable on this platform".into())
            }
        }
        Format::Svg => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let (image, size) = formats::render_svg(&bytes, 1600)?;
            let source = String::from_utf8_lossy(&bytes).into_owned();
            Ok(Document::Svg {
                image,
                size,
                source,
            })
        }
        Format::Movie => {
            let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("Not a regular file".into());
            }
            Ok(Document::Video(formats::probe_video(path)))
        }
        Format::Csv(delimiter) => {
            let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("Not a regular file".into());
            }
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let rows = formats::parse_csv(&text, delimiter);
            Ok(Document::Csv { text, rows })
        }
        Format::Notebook => {
            let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("Not a regular file".into());
            }
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            match formats::parse_notebook(&text) {
                Ok(notebook) => Ok(Document::Notebook { text, notebook }),
                Err(_) => Ok(Document::Text(text)),
            }
        }
        _ => {
            let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("Not a regular file".into());
            }
            std::fs::read_to_string(path)
                .map(Document::Text)
                .map_err(|e| e.to_string())
        }
    }
}

fn index_lines(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let i = start;
            start += line.len();
            i..i + line.trim_end_matches(['\r', '\n']).len()
        })
        .collect()
}

impl Page {
    fn load(&mut self, ui: &Ui, state: &State, tab: &Tab) {
        if let Some(rx) = &self.waiting {
            let read = match rx.try_recv() {
                Ok(value) => value,
                Err(mpsc::TryRecvError::Empty) => return,
                _ => Err("The reader stopped".into()),
            };
            self.waiting = None;
            match read {
                Ok(Document::Image(frames, pages)) => {
                    self.pages = pages;
                    self.frame = 0;
                    self.since = None;
                    self.frames = frames;
                    let first = self.frames.first().map(|(image, _)| image.clone());
                    self.picture = first
                        .map(|image| ui.ctx().load_texture("viewer", image, Default::default()));
                    if self.frames.len() < 2 {
                        self.frames.clear();
                    }
                }
                Ok(Document::Svg {
                    image,
                    size,
                    source,
                }) => {
                    self.drawing = Some(size);
                    self.picture = Some(ui.ctx().load_texture(
                        "viewer-svg",
                        image,
                        Default::default(),
                    ));
                    self.text = Some(source.into());
                }
                Ok(Document::Csv { text, rows }) => {
                    self.csv_rows = Some(rows);
                    self.text = Some(text.into());
                }
                Ok(Document::Notebook { text, notebook }) => {
                    self.notebook = Some(notebook);
                    self.notebook_textures.clear();
                    self.text = Some(text.into());
                }
                Ok(Document::Video(info)) => {
                    self.video = Some((info.duration, info.dimensions));
                    self.picture = info.poster.map(|img| {
                        ui.ctx()
                            .load_texture("viewer-video", img, Default::default())
                    });
                }
                Ok(Document::Markdown(text, doc)) => {
                    self.text = Some(text.into());
                    self.markdown = Some(doc);
                }
                Ok(Document::Text(text)) => self.text = Some(text.into()),
                Ok(Document::Log(text, error, cut)) => {
                    self.text = Some(text.into());
                    self.start = Some(error);
                    self.log_cut = cut;
                }
                Err(e) => self.error = Some(e),
            }
            if let Some(text) = &self.text {
                self.lines = index_lines(text);
                self.search_cached_query.clear();
            }
        }
        if self.picture.is_some()
            || self.text.is_some()
            || self.video.is_some()
            || self.error.is_some()
        {
            return;
        }
        if let Tab::Viewer(_, path) = tab
            && Format::of(path) == Format::Html
            && let Some(site) = site::Site::new(state, tab)
            && let Some(runtime) = &state.runtime
        {
            let (tx, rx) = mpsc::channel();
            self.waiting = Some(rx);
            let ctx = ui.ctx().clone();
            runtime.spawn(async move {
                let _ = tx.send(site.source().await.map(Document::Text));
                ctx.request_repaint();
            });
            return;
        }
        if !state.reaches(tab.environment())
            || matches!(tab, Tab::Viewer(..)) && !state.hosts.is_local(tab.environment())
        {
            self.error = Some("This file is on another host".into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.waiting = Some(rx);
        match tab {
            Tab::Viewer(_, path) if Format::of(path) == Format::Image => state.ask_in(
                tab.environment(),
                Ask::Picture {
                    path: path.clone(),
                    whole: true,
                },
                move |a| {
                    let _ = tx.send(match a {
                        Answer::Picture { url: Some(url) } => picture(&url),
                        Answer::Failed { text } => Err(text),
                        _ => Err("Picture unavailable".into()),
                    });
                    vec![]
                },
            ),
            Tab::CheckLog {
                repository, job, ..
            } => state.ask_in(
                tab.environment(),
                Ask::GitHubCheckLog {
                    repository: repository.clone(),
                    job: job.id,
                },
                move |a| {
                    let _ = tx.send(match a {
                        Answer::CheckLog { log } => match log.log {
                            Log::Excerpt { text, cut } => {
                                Ok(Document::Log(text, log.first_error, cut))
                            }
                            Log::Unread { why } => Err(why),
                        },
                        Answer::Failed { text } => Err(text),
                        _ => Err("Check log unavailable".into()),
                    });
                    vec![]
                },
            ),
            Tab::Drawn { id, session, .. } => {
                let shown = &state.view.details.shown;
                let whole = ui.data(|d| d.get_temp::<(u64, Arc<str>)>(drawn_key()));
                let whole = whole.filter(|(of, _)| of == id).map(|(_, url)| url);
                let small = shown
                    .drawn
                    .iter()
                    .find(|s| {
                        matches!(s.source, Source::Console { id: i, .. } if i == *id)
                            && shown.session.as_ref() == Some(session)
                    })
                    .and_then(|s| s.thumb.as_deref());
                let _ = tx.send(whole.as_deref().or(small).map_or_else(
                    || Err("This console picture is no longer available".into()),
                    picture,
                ));
                ui.ctx().request_repaint();
            }
            Tab::Viewer(_, path) => {
                let Some(runtime) = &state.runtime else {
                    return;
                };
                let path = path.clone();
                let page = self.page;
                let pdf_w = formats::pdf_width(self.zoom);
                self.pdf_rendered_width = pdf_w;
                let ctx = ui.ctx().clone();
                let root = (Format::of(&path) == Format::Markdown).then(|| {
                    use tsumugi_core::tree;
                    let work = state.view.hosts.work(tab.environment());
                    tree::place_of_tab(tree::listed(work), tree::terminals(work), tab)
                        .map(|place| place.worktree)
                        .or_else(|| path.parent().map(Path::to_owned))
                        .unwrap_or_default()
                });
                runtime.spawn_blocking(move || {
                    let _ = tx.send(match root {
                        Some(root) => markdown::read(&path, &root, &ctx),
                        None => local(&path, page, pdf_w),
                    });
                    ctx.request_repaint();
                });
            }
            _ => (),
        }
    }

    /// Shows the frame whose turn it is, and wakes the window for the next.
    fn play(&mut self, ctx: &egui::Context) {
        let (false, Some(texture)) = (self.still || self.frames.is_empty(), &mut self.picture)
        else {
            return;
        };
        let now = std::time::Instant::now();
        let since = *self.since.get_or_insert(now);
        let stands = self.frames[self.frame].1;
        let passed = now - since;
        if passed < stands {
            ctx.request_repaint_after(stands - passed);
            return;
        }
        self.frame = (self.frame + 1) % self.frames.len();
        self.since = Some(now);
        let (image, stands) = &self.frames[self.frame];
        texture.set(image.clone(), Default::default());
        ctx.request_repaint_after(*stands);
    }
}

fn search_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("viewer-search", id))
}

fn goto_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("viewer-goto", id))
}

fn page_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("viewer-page", id))
}

#[derive(Default)]
pub struct Pane(HashMap<(WindowId, Tab), Page>);

impl pane_router::Pane for Pane {
    fn editing(&self, ctx: &egui::Context) -> bool {
        self.0.keys().any(|(id, _)| {
            ctx.memory(|m| {
                m.has_focus(search_id(*id))
                    || m.has_focus(goto_id(*id))
                    || m.has_focus(page_id(*id))
            })
        })
    }

    fn show(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        if !matches!(
            tab,
            Tab::Viewer(..) | Tab::Drawn { .. } | Tab::CheckLog { .. }
        ) {
            return false;
        }
        let windows = &draw.state.view.content.windows;
        self.0
            .retain(|(id, tab), _| windows.shows(*id) == Some(tab));
        let page = self.0.entry((id, tab.clone())).or_default();
        let format = match tab {
            Tab::Viewer(_, p) => Format::of(p),
            Tab::Drawn { .. } => Format::Image,
            Tab::CheckLog { .. } => Format::Plain,
            _ => Format::Plain,
        };
        let mut actions = Actions::take(ui, id, tab);
        let mut scroll = 0.;
        let mut offset = None;
        let height = ui.available_height();
        let old_page = page.page;
        let old_pdf_w = page.pdf_rendered_width;

        let html_preview = format == Format::Html && !page.preview_failed;
        let has_preview_toggle = html_preview
            || matches!(
                format,
                Format::Markdown | Format::Svg | Format::Csv(_) | Format::Notebook
            );
        for action in &actions {
            if let V::Location(line, _) = action
                && (has_preview_toggle || format == Format::Plain)
            {
                page.raw_mode = true;
                let index = line.saturating_sub(1) as usize;
                page.selected_line = Some(index);
                page.pending_scroll_line = Some(index);
            }
        }
        let showing_text_lines =
            page.text.is_some() && source_lines(format, page.raw_mode, html_preview);

        ui.horizontal_wrapped(|ui| {
            if let Tab::CheckLog { job, number, .. } = tab {
                ui.strong(&job.name);
                ui.label(
                    RichText::new(format!("PR #{number}"))
                        .size(12.)
                        .color(draw.theme.var("--text-3")),
                );
                let r = parts::compact(ui, draw.theme, "Re-run failed jobs", true);
                a11y::button(&r, "Re-run failed jobs");
                if r.clicked() {
                    actions.push(V::Rerun)
                }
            }
            if has_preview_toggle && page.text.is_some() {
                let preview_label = match format {
                    Format::Csv(_) => "Table",
                    Format::Notebook => "Notebook",
                    _ => "Preview",
                };
                let pr = parts::option(ui, draw.theme, !page.raw_mode, preview_label);
                a11y::toggle(&pr, !page.raw_mode, preview_label);
                if pr.clicked() {
                    page.raw_mode = false;
                }
                let sr = parts::option(ui, draw.theme, page.raw_mode, "Source");
                a11y::toggle(&sr, page.raw_mode, "Source");
                if sr.clicked() {
                    page.raw_mode = true;
                }
            }
            if format == Format::Html
                && let Tab::Viewer(env, path) = tab
            {
                let br = parts::compact(ui, draw.theme, "Open in Browser", true);
                a11y::button(&br, "Open HTML file in browser");
                if br.clicked() {
                    draw.out.push(Msg::OpenLink {
                        environment: env.clone(),
                        url: formats::file_url(path),
                        modifier: false,
                    });
                }
            }
            if page.pages > 1 {
                let prev_r = parts::compact(ui, draw.theme, "Previous", page.page > 0);
                a11y::button(&prev_r, "Previous page");
                if prev_r.clicked() {
                    actions.push(V::PagePrev)
                }
                let pe = ui.add(
                    egui::TextEdit::singleline(&mut page.page_input)
                        .id(page_id(id))
                        .desired_width(42.),
                );
                a11y::field(&pe, "Go to page");
                if pe.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some(p) = formats::parse_line_number(&page.page_input, page.pages) {
                        page.page = p;
                        page.page_input = (p + 1).to_string();
                    } else {
                        page.page_input = (page.page + 1).to_string();
                    }
                }
                ui.label(format!("/ {}", page.pages));
                let next_r = parts::compact(ui, draw.theme, "Next", page.page + 1 < page.pages);
                a11y::button(&next_r, "Next page");
                if next_r.clicked() {
                    actions.push(V::PageNext)
                }
            }
            let zoomable = (page.picture.is_some() && !page.raw_mode && format != Format::Movie)
                || (format == Format::Markdown && !page.raw_mode && page.text.is_some());
            if zoomable {
                for (label, name, action) in [
                    ("−", "Zoom out", V::ZoomOut),
                    ("Fit", "Reset zoom", V::ZoomFit),
                    ("+", "Zoom in", V::ZoomIn),
                ] {
                    let btn = parts::compact(ui, draw.theme, label, true);
                    a11y::button(&btn, name);
                    if btn.clicked() {
                        actions.push(action)
                    }
                }
                ui.label(format!("{}%", page.zoom.percent()));
            }
            if page.text.is_some() {
                let find_r = parts::option(ui, draw.theme, page.search_open, "Find");
                a11y::toggle(&find_r, page.search_open, "Find in file");
                if find_r.clicked() {
                    page.search_open = !page.search_open;
                    if page.search_open {
                        ui.memory_mut(|m| m.request_focus(search_id(id)));
                    }
                }
            }
            if showing_text_lines {
                let goto_r = parts::option(ui, draw.theme, page.goto_open, "Go to line");
                a11y::toggle(&goto_r, page.goto_open, "Go to line");
                if goto_r.clicked() {
                    page.goto_open = !page.goto_open;
                    if page.goto_open {
                        ui.memory_mut(|m| m.request_focus(goto_id(id)));
                    }
                }
                let lines_r = parts::option(ui, draw.theme, page.show_lines, "Lines");
                a11y::toggle(&lines_r, page.show_lines, "Toggle line numbers");
                if lines_r.clicked() {
                    page.show_lines = !page.show_lines;
                }
            }
            if let Some(text) = &page.text {
                let copy_r = parts::compact(ui, draw.theme, "Copy", true);
                a11y::button(&copy_r, "Copy file contents");
                if copy_r.clicked() {
                    ui.ctx().copy_text(text.to_string());
                }
                if showing_text_lines
                    && let Some(line_idx) = page.selected_line
                    && let Some(range) = page.lines.get(line_idx)
                {
                    let copy_line_r = parts::compact(ui, draw.theme, "Copy line", true);
                    a11y::button(&copy_line_r, "Copy selected line");
                    if copy_line_r.clicked() {
                        ui.ctx().copy_text(text[range.clone()].to_owned());
                    }
                }
            }
            if let Tab::Viewer(_, path) = tab {
                let path_r = parts::compact(ui, draw.theme, "Copy path", true);
                a11y::button(&path_r, "Copy file path");
                if path_r.clicked() {
                    ui.ctx().copy_text(path.display().to_string());
                }
            }
            let reload_r = parts::compact(ui, draw.theme, "Reload", true);
            a11y::button(&reload_r, "Reload file");
            if reload_r.clicked() {
                actions.push(V::Reload)
            }
        });

        for a in actions {
            #[cfg(target_os = "linux")]
            if format == Format::Movie && matches!(a, V::PlayToggle | V::SeekBack | V::SeekForward)
            {
                PREVIEWS.with_borrow(|pages| {
                    if let Some(preview) = pages.get(&(id, tab.clone())) {
                        preview.media(a)
                    }
                });
            }
            match a {
                V::ScrollUp => scroll += 22.,
                V::ScrollDown => scroll -= 22.,
                V::ScrollHalfDown => scroll -= height / 2.,
                V::ScrollHalfUp => scroll += height / 2.,
                V::ScrollTop => offset = Some(0.),
                V::ScrollBottom => offset = Some(f32::MAX),
                V::CopyPath => match tab {
                    Tab::Viewer(_, p) => ui.ctx().copy_text(p.display().to_string()),
                    Tab::CheckLog { .. } => {
                        if let Some(text) = &page.text {
                            ui.ctx().copy_text(text.to_string());
                        }
                    }
                    _ => {}
                },
                V::ZoomIn => page.zoom = page.zoom.zoom_in(),
                V::ZoomOut => page.zoom = page.zoom.zoom_out(),
                V::ZoomFit => page.zoom = Zoom::FIT,
                V::PlayToggle => {
                    page.still = !page.still;
                    page.since = None
                }
                V::PageNext if page.page + 1 < page.pages => {
                    page.page += 1;
                    page.page_input = (page.page + 1).to_string();
                }
                V::PagePrev => {
                    page.page = page.page.saturating_sub(1);
                    page.page_input = (page.page + 1).to_string();
                }
                V::Diff(Diff::Search) if page.text.is_some() => {
                    page.search_open = true;
                    ui.memory_mut(|m| m.request_focus(search_id(id)));
                }
                V::Diff(Diff::Found(way)) if page.text.is_some() => {
                    page.step_search(way);
                }
                V::Reload => {
                    #[cfg(target_os = "linux")]
                    PREVIEWS.with_borrow_mut(|pages| pages.remove(&(id, tab.clone())));
                    *page = Page::new();
                }
                V::Rerun => {
                    if let Tab::CheckLog { job, .. } = tab {
                        match job.run {
                            Some(run) => draw.out.push(Msg::GitHubAsk(Write::Rerun { run })),
                            None => draw.out.push(Msg::Notice(
                                "This check's address does not name its Actions run, so its jobs cannot be run again here; open it on GitHub".into(),
                            )),
                        }
                    }
                }
                V::Close => {
                    if page.search_open {
                        page.search_open = false;
                    } else if page.goto_open {
                        page.goto_open = false;
                    } else {
                        draw.out.push(Msg::Window(Action::WindowQuit))
                    }
                }
                _ => (),
            }
        }

        // Inline Find bar.
        if page.search_open && page.text.is_some() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Find:")
                        .size(12.)
                        .color(draw.theme.var("--text-2")),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut page.search_query)
                        .id(search_id(id))
                        .hint_text("Search in file…")
                        .desired_width(220.),
                );
                a11y::field(&edit, "Find in file");
                page.update_search();
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) && edit.has_focus() {
                    page.search_open = false;
                } else if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let way = if ui.input(|i| i.modifiers.shift) {
                        Way::Prev
                    } else {
                        Way::Next
                    };
                    page.step_search(way);
                    edit.request_focus();
                }
                let prev_r = parts::compact(ui, draw.theme, "Prev", true);
                a11y::button(&prev_r, "Previous match");
                if prev_r.clicked() {
                    page.step_search(Way::Prev);
                }
                let next_r = parts::compact(ui, draw.theme, "Next", true);
                a11y::button(&next_r, "Next match");
                if next_r.clicked() {
                    page.step_search(Way::Next);
                }
                let count_label = if page.search_query.is_empty() {
                    String::new()
                } else if page.search_matches.is_empty() {
                    "No matches".into()
                } else {
                    format!("{} / {}", page.search_cursor + 1, page.search_matches.len())
                };
                if !count_label.is_empty() {
                    ui.label(
                        RichText::new(count_label)
                            .size(11.)
                            .color(draw.theme.var("--text-3")),
                    );
                }
                let close_r = parts::compact(ui, draw.theme, "Close", true);
                a11y::button(&close_r, "Close find");
                if close_r.clicked() {
                    page.search_open = false;
                }
            });
        }

        // Inline Go-to-line bar.
        if page.goto_open && showing_text_lines {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Line:")
                        .size(12.)
                        .color(draw.theme.var("--text-2")),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut page.goto_input)
                        .id(goto_id(id))
                        .hint_text(format!("1..{}", page.lines.len().max(1)))
                        .desired_width(100.),
                );
                a11y::field(&edit, "Go to line number");
                let mut jump = false;
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) && edit.has_focus() {
                    page.goto_open = false;
                } else if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    jump = true;
                }
                let go_r = parts::compact(ui, draw.theme, "Go", true);
                a11y::button(&go_r, "Jump to line");
                if go_r.clicked() {
                    jump = true;
                }
                if jump
                    && let Some(line_idx) =
                        formats::parse_line_number(&page.goto_input, page.lines.len())
                {
                    page.selected_line = Some(line_idx);
                    page.pending_scroll_line = Some(line_idx);
                    page.goto_open = false;
                }
                let close_r = parts::compact(ui, draw.theme, "Close", true);
                a11y::button(&close_r, "Close go to line");
                if close_r.clicked() {
                    page.goto_open = false;
                }
            });
        }

        let pdf_zoom_changed = format == Format::Pdf
            && old_pdf_w > 0
            && formats::pdf_width(page.zoom) != old_pdf_w
            && page.waiting.is_none();
        if old_page != page.page || pdf_zoom_changed {
            page.picture = None;
            page.waiting = None;
            page.error = None;
            if old_page != page.page {
                offset = Some(0.);
            }
        }
        if format != Format::Movie || page.preview_failed {
            page.load(ui, draw.state, tab);
            page.play(ui.ctx());
        }

        #[cfg(target_os = "linux")]
        if !page.preview_failed
            && (format == Format::Movie || format == Format::Html && page.text.is_some())
        {
            let key = (id, tab.clone());
            if !embedded(format, page.raw_mode, page.preview_failed) {
                PREVIEWS.with_borrow_mut(|pages| pages.remove(&key));
            } else {
                let shown = PREVIEWS.with_borrow_mut(|pages| {
                    use std::collections::hash_map::Entry;
                    let preview = match pages.entry(key.clone()) {
                        Entry::Occupied(o) => o.into_mut(),
                        Entry::Vacant(v) => {
                            let runtime = draw.state.runtime.as_ref()?;
                            let (url, server) = site::Site::new(draw.state, tab)?.start(runtime)?;
                            v.insert(crate::browser::preview::Preview::new(
                                ui.ctx(),
                                url,
                                server,
                                format == Format::Movie,
                            ))
                        }
                    };
                    preview.show(ui, draw, scroll, offset).then_some(())
                });
                if shown.is_some() {
                    return true;
                }
                PREVIEWS.with_borrow_mut(|pages| pages.remove(&key));
                page.preview_failed = true;
                if format == Format::Movie && !draw.state.hosts.is_local(tab.environment()) {
                    page.video = Some((None, None));
                }
                ui.ctx().request_repaint();
            }
        }

        if page.log_cut {
            ui.label(
                RichText::new("Only the end of the log is shown; earlier lines were left out.")
                    .size(11.)
                    .color(draw.theme.var("--text-3")),
            );
        }

        let row_h = 20.;
        let stride = row_h + ui.spacing().item_spacing.y;
        if let Some(at) = page.start.take() {
            offset = Some(log_offset(at, stride, height));
            if let Some(err_line) = at {
                page.selected_line = Some(err_line);
            }
        }
        if page.text.is_some()
            && let Some(line_idx) = page.pending_scroll_line.take()
        {
            offset = Some((line_idx as f32 * stride - height * 0.35).max(0.));
        }
        let (area, go) = viewer_scroll(offset, scroll);
        let room = ui.available_size();

        if let Some(e) = &page.error {
            ui.vertical(|ui| {
                ui.label(RichText::new(e).color(draw.theme.var("--fail")));
                if let Tab::Viewer(env, path) = tab {
                    let open_r = parts::compact(ui, draw.theme, "Open externally", true);
                    a11y::button(&open_r, "Open file externally");
                    if open_r.clicked() {
                        draw.out.push(Msg::OpenLink {
                            environment: env.clone(),
                            url: formats::file_url(path),
                            modifier: true,
                        });
                    }
                }
            });
        } else if format == Format::Movie
            && let Some((duration, dims)) = page.video
        {
            area.show_scroll(ui, draw.theme, |ui| {
                go(ui);
                ui.add_space(12.);
                ui.vertical_centered(|ui| {
                    if let Some(texture) = &page.picture {
                        let max_room = vec2((room.x - 40.).max(120.), (room.y - 120.).max(120.));
                        let size = fit(texture.resolution_vec2(), max_room, Zoom::FIT);
                        ui.add(egui::Image::new((texture.id(), size)));
                        ui.add_space(8.);
                    }
                    let mut meta = Vec::new();
                    if let Some((w, h)) = dims {
                        meta.push(format!("{w}×{h}"));
                    }
                    if let Some(d) = duration {
                        meta.push(formats::format_duration(d));
                    }
                    if !meta.is_empty() {
                        ui.label(
                            RichText::new(meta.join(" · "))
                                .size(12.)
                                .color(draw.theme.var("--text-2")),
                        );
                    }
                    if cfg!(target_os = "linux") && page.preview_failed {
                        ui.label(
                            RichText::new("This video's format cannot play here")
                                .size(12.)
                                .color(draw.theme.var("--text-3")),
                        );
                        ui.add_space(4.);
                    }
                    if let Tab::Viewer(env, path) = tab {
                        let open_r =
                            parts::compact(ui, draw.theme, "Open in external player", true);
                        a11y::button(&open_r, "Open video in external player");
                        if open_r.clicked() {
                            draw.out.push(Msg::OpenLink {
                                environment: env.clone(),
                                url: formats::file_url(path),
                                modifier: true,
                            });
                        }
                    }
                });
            });
        } else if !page.raw_mode
            && let Some(texture) = &page.picture
            && matches!(format, Format::Image | Format::Svg | Format::Pdf)
        {
            area.show_scroll(ui, draw.theme, |ui| {
                go(ui);
                let size = match page.drawing.filter(|_| format == Format::Svg) {
                    Some(size) => fit(size, room.min(size), page.zoom),
                    None => fit(texture.resolution_vec2(), room, page.zoom),
                };
                // In the middle of the room it leaves.
                let space = (room - size).max(Vec2::ZERO) / 2.;
                ui.add_space(space.y);
                let mut picture = egui::Image::new((texture.id(), size)).sense(Sense::click());
                if format == Format::Pdf {
                    // The paper, which a page leaves clear.
                    picture = picture.bg_fill(egui::Color32::WHITE);
                }
                let row = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.add_space(space.x);
                    ui.add(picture)
                });
                let r = row.inner;
                if r.double_clicked() && format != Format::Pdf {
                    draw.out.push(Msg::LightboxOpen(tab.clone()))
                }
            });
        } else if !page.raw_mode
            && format == Format::Csv(',')
            && let Some(rows) = &page.csv_rows
        {
            show_csv_table(ui, area, rows, &page.search_query, draw.theme, go);
        } else if !page.raw_mode
            && format == Format::Csv('\t')
            && let Some(rows) = &page.csv_rows
        {
            show_csv_table(ui, area, rows, &page.search_query, draw.theme, go);
        } else if !page.raw_mode
            && format == Format::Notebook
            && let Some(nb) = &page.notebook
        {
            let ctx = ui.ctx().clone();
            show_notebook(
                ui,
                area,
                nb,
                &mut page.notebook_textures,
                &ctx,
                room.x,
                draw,
                go,
            );
        } else if page.text.is_some() {
            if !page.raw_mode
                && let Some(doc) = &mut page.markdown
            {
                doc.recolour(syntax::rev(), Colouring::AtOnce(ui.ctx()));
                area.show_scroll(ui, draw.theme, |ui| {
                    go(ui);
                    // Its words in a column in the middle.
                    let side = ((room.x - 860.) / 2.).max(16.);
                    ui.add_space(20.);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width((room.x - side * 2.).max(1.));
                            crate::markdown::display(ui, doc, markdown_size(page.zoom), None, draw)
                        });
                    });
                    ui.add_space(20.);
                });
            } else {
                let runtime = draw.state.runtime.as_ref();
                page.colour(tab, syntax::rev(), ui.ctx(), |work| {
                    if let Some(runtime) = runtime {
                        runtime.spawn_blocking(work);
                    }
                });
                let Some(text) = &page.text else {
                    return true;
                };
                let colours = &page.colours;
                let total_lines = page.lines.len();
                let digits = total_lines.max(1).to_string().len().max(3);
                let gutter_w = digits as f32 * 8. + 16.;
                let theme = draw.theme;
                let query = page.search_query.clone();
                let show_lines = page.show_lines;
                let selected_line = page.selected_line;
                let mut clicked_line = None;
                let mono = FontId::monospace(12.);
                let ink = theme.var("--text");
                let quiet = theme.var("--text-3");
                let palette = syntax::palette(theme);
                let wait = theme.var("--wait");
                let current = page.search_matches.get(page.search_cursor).copied();
                area.show_scroll_rows(ui, theme, row_h, total_lines, |ui, rows| {
                    go(ui);
                    for i in rows {
                        let line = &text[page.lines[i].clone()];
                        let is_selected = selected_line == Some(i);
                        // Painted under the row, so its colours stay clear.
                        let ground = ui.painter().add(egui::Shape::Noop);
                        let row_resp = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.;
                            if show_lines {
                                let (g_rect, g_r) =
                                    ui.allocate_exact_size(vec2(gutter_w, row_h), Sense::click());
                                if is_selected {
                                    ui.painter().rect_filled(g_rect, 0., theme.var("--select"));
                                } else {
                                    ui.painter().rect_filled(g_rect, 0., theme.var("--side"));
                                }
                                ui.painter().vline(
                                    g_rect.right().round(),
                                    g_rect.y_range(),
                                    (1., theme.var("--divider")),
                                );
                                ui.painter().text(
                                    egui::pos2(g_rect.right() - 8., g_rect.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    i + 1,
                                    FontId::monospace(11.),
                                    if is_selected { ink } else { quiet },
                                );
                                if g_r.clicked() {
                                    clicked_line = Some(i);
                                }
                            }
                            let job = formats::highlighted_line(
                                line,
                                colours.get(i).map_or(&[][..], Vec::as_slice),
                                &query,
                                mono.clone(),
                                &palette,
                                wait,
                                current == Some(i),
                            );
                            let lr = ui.add(egui::Label::new(job).extend().selectable(true));
                            if lr.clicked() {
                                clicked_line = Some(i);
                            }
                        });
                        if is_selected {
                            ui.painter().set(
                                ground,
                                egui::Shape::rect_filled(
                                    row_resp.response.rect,
                                    0.,
                                    theme.accent.gamma_multiply(0.10),
                                ),
                            );
                        }
                    }
                });
                if let Some(i) = clicked_line {
                    page.selected_line = Some(i);
                }
            }
        } else {
            ui.spinner();
        }
        true
    }
}

fn show_csv_table(
    ui: &mut Ui,
    area: ScrollArea,
    rows: &[Vec<String>],
    query: &str,
    theme: &theme::Theme,
    go: impl FnOnce(&mut Ui),
) {
    if rows.is_empty() {
        ui.label(RichText::new("Empty table").color(theme.var("--text-3")));
        return;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let col_w = 150.0f32;
    let row_h = 24.0f32;
    let careful = query.chars().any(char::is_uppercase);
    let needle = if careful {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    area.show_scroll_rows(ui, theme, row_h, rows.len(), |ui, range| {
        go(ui);
        for r_idx in range {
            let row = &rows[r_idx];
            let is_head = r_idx == 0;
            let row_matches = !needle.is_empty()
                && row.iter().any(|cell| {
                    if careful {
                        cell.contains(&needle)
                    } else {
                        cell.to_lowercase().contains(&needle)
                    }
                });
            let total_w = 48. + cols as f32 * col_w;
            let (rect, _) = ui.allocate_exact_size(vec2(total_w, row_h), Sense::hover());
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            if is_head {
                painter.rect_filled(rect, 0., theme.var("--raised"));
            } else if row_matches {
                painter.rect_filled(rect, 0., theme.var("--wait-tint"));
            } else if r_idx % 2 == 0 {
                painter.rect_filled(rect, 0., theme.var("--surface-faint"));
            }
            painter.hline(
                rect.x_range(),
                rect.bottom().round(),
                (1., theme.var("--line")),
            );
            let y = rect.center().y;
            painter.text(
                egui::pos2(rect.left() + 40., y),
                egui::Align2::RIGHT_CENTER,
                if is_head {
                    "#".to_owned()
                } else {
                    r_idx.to_string()
                },
                FontId::monospace(11.),
                theme.var("--text-3"),
            );
            let mut x = rect.left() + 48.;
            let font = if is_head {
                theme::bold(12.)
            } else {
                FontId::proportional(12.)
            };
            let ink = theme.var("--text");
            for c in 0..cols {
                painter.vline(x.round(), rect.y_range(), (1., theme.var("--line")));
                let cell = row.get(c).map(String::as_str).unwrap_or("");
                let g = theme::line(&painter, cell, font.clone(), ink, col_w - 14.);
                painter.galley(egui::pos2(x + 7., y - g.size().y * 0.5), g, Color32::WHITE);
                x += col_w;
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn show_notebook(
    ui: &mut Ui,
    area: ScrollArea,
    nb: &formats::Notebook,
    textures: &mut HashMap<(usize, usize), TextureHandle>,
    ctx: &egui::Context,
    room_x: f32,
    draw: &mut Draw<'_>,
    go: impl FnOnce(&mut Ui),
) {
    area.show_scroll(ui, draw.theme, |ui| {
        go(ui);
        let side = ((room_x - 860.) / 2.).max(16.);
        let col_w = (room_x - side * 2.).max(160.);
        ui.add_space(16.);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.spacing_mut().item_spacing.y = 10.;
                for (ci, cell) in nb.cells.iter().enumerate() {
                    match cell.kind {
                        CellKind::Markdown => {
                            crate::markdown::show(ui, &cell.source, 14., draw);
                        }
                        CellKind::Code | CellKind::Raw => {
                            let label = match (cell.kind, cell.execution) {
                                (CellKind::Code, Some(n)) => format!("In [{n}]:"),
                                (CellKind::Code, None) => "In [ ]:".into(),
                                _ => "Raw".into(),
                            };
                            egui::Frame::NONE
                                .fill(draw.theme.var("--raised"))
                                .stroke((1., draw.theme.var("--line")))
                                .corner_radius(6.)
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&label)
                                                .monospace()
                                                .size(11.)
                                                .color(draw.theme.var("--coord")),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let cr =
                                                    parts::compact(ui, draw.theme, "Copy", true);
                                                a11y::button(&cr, "Copy cell source");
                                                if cr.clicked() {
                                                    ctx.copy_text(cell.source.clone());
                                                }
                                            },
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&cell.source)
                                                .monospace()
                                                .size(12.)
                                                .color(draw.theme.var("--text")),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                });
                            for (oi, out) in cell.outputs.iter().enumerate() {
                                match out {
                                    CellOutput::Text(t) => {
                                        egui::Frame::NONE
                                            .stroke((1., draw.theme.var("--divider")))
                                            .corner_radius(4.)
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(t.trim_end())
                                                            .monospace()
                                                            .size(12.)
                                                            .color(draw.theme.var("--text-2")),
                                                    )
                                                    .wrap()
                                                    .selectable(true),
                                                );
                                            });
                                    }
                                    CellOutput::Error(err) => {
                                        egui::Frame::NONE
                                            .fill(draw.theme.var("--fail-tint"))
                                            .stroke((1., draw.theme.var("--fail")))
                                            .corner_radius(4.)
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(err)
                                                            .monospace()
                                                            .size(11.)
                                                            .color(draw.theme.var("--fail")),
                                                    )
                                                    .wrap()
                                                    .selectable(true),
                                                );
                                            });
                                    }
                                    CellOutput::Image(img) => {
                                        let tex = textures.entry((ci, oi)).or_insert_with(|| {
                                            ctx.load_texture(
                                                format!("nb-{ci}-{oi}"),
                                                img.clone(),
                                                Default::default(),
                                            )
                                        });
                                        let size = fit(
                                            tex.resolution_vec2(),
                                            vec2(col_w, 480.),
                                            Zoom::FIT,
                                        );
                                        ui.add(egui::Image::new((tex.id(), size)));
                                    }
                                }
                            }
                        }
                    }
                }
            });
        });
        ui.add_space(16.);
    });
}
