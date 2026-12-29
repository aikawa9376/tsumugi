//! Local documents, host pictures and Actions logs.
use crate::{client::State, pane_router, part::Part, review::Actions, sidebar::Draw};
use eframe::egui::{self, ScrollArea, TextureHandle, Ui, Vec2};
use std::{collections::HashMap, path::Path, sync::mpsc};
use tsumugi_core::{
    actions::Action,
    content::{Tab, WindowId},
    details::Source,
    effect::Effect,
    msg::Msg,
    overlay::Holder,
    state::ViewState,
    viewers::{FileKind, ViewerAction as V, Zoom},
};
use tsumugi_model::github::{Log, Write};
use tsumugi_protocol::{Answer, Ask};
#[cfg(test)]
mod tests;

// The renderer's own tests and platform dependencies live in the desktop crate.
#[cfg(all(target_os = "linux", not(test)))]
#[path = "../../../window/src/viewers/pdf.rs"]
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
            self.light = Some((tab.clone(), Page::default()))
        }
        let Some((_, page)) = &mut self.light else {
            return;
        };
        let room = ctx.content_rect().size() * 0.85;
        let modal = egui::Modal::new(egui::Id::unique("lightbox"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18.))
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
                        let btn = ui.button(label);
                        crate::a11y::button(&btn, name);
                        if btn.clicked() {
                            draw.out.push(Msg::LightboxAction(action))
                        }
                    }
                });
                page.load(ui, draw.state, tab);
                page.play(ui.ctx());
                let (rect, r) = ui.allocate_exact_size(
                    egui::vec2(room.x, (room.y - 48.).max(1.)),
                    egui::Sense::drag(),
                );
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
                        egui::Color32::WHITE,
                    );
                } else if let Some(e) = &page.error {
                    ui.label(e);
                } else {
                    ui.spinner();
                }
            });
        crate::a11y::dialog(&modal.response, "Image viewer");
        if modal.should_close() {
            draw.out.push(Msg::LightboxAction(Action::LightboxClose))
        }
    }
}

enum Document {
    Text(String),
    Image(Vec<Frame>, usize),
    Log(String, Option<usize>),
}
/// A picture, and how long it stands before the next where there are several.
type Frame = (egui::ColorImage, std::time::Duration);
/// How much the frames of one moving picture may take.
const MOVING: usize = 160 << 20;
type Read = Result<Document, String>;
#[derive(Default)]
struct Page {
    waiting: Option<mpsc::Receiver<Read>>,
    picture: Option<TextureHandle>,
    frames: Vec<Frame>,
    /// The frame shown, since when, and whether it was stopped there.
    frame: usize,
    since: Option<std::time::Instant>,
    still: bool,
    error: Option<String>,
    text: Option<String>,
    lines: Vec<std::ops::Range<usize>>,
    start: Option<Option<usize>>,
    zoom: Zoom,
    page: usize,
    pages: usize,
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
fn picture(url: &str) -> Read {
    use base64::Engine;
    let bytes = url
        .split_once(',')
        .and_then(|(_, data)| base64::engine::general_purpose::STANDARD.decode(data).ok())
        .ok_or("Cannot decode this picture")?;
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
fn local(path: &Path, page: usize) -> Read {
    match FileKind::of(path) {
        FileKind::Pdf => {
            #[cfg(all(target_os = "linux", not(test)))]
            {
                let pages =
                    pdf::page_count(path).ok_or("Cannot count PDF pages with Ghostscript")?;
                let png = pdf::page_png(path, page, 1600).ok_or("Cannot render this PDF page")?;
                image(&png, pages)
            }
            #[cfg(not(all(target_os = "linux", not(test))))]
            {
                let _ = page;
                Err("PDF rendering is unavailable on this platform".into())
            }
        }
        FileKind::Movie => Err("Movie playback is unavailable".into()),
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
                Ok(Document::Text(text)) => self.text = Some(text),
                Ok(Document::Log(text, error)) => {
                    self.text = Some(text);
                    self.start = Some(error)
                }
                Err(e) => self.error = Some(e),
            }
            if let Some(text) = &self.text {
                let mut start = 0;
                self.lines = text
                    .split_inclusive('\n')
                    .map(|line| {
                        let i = start;
                        start += line.len();
                        i..i + line.trim_end_matches(['\r', '\n']).len()
                    })
                    .collect();
            }
        }
        if self.picture.is_some() || self.text.is_some() || self.error.is_some() {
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
            Tab::Viewer(_, path) if FileKind::of(path) == FileKind::Image => state.ask_in(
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
                            Log::Excerpt { text, .. } => Ok(Document::Log(text, log.first_error)),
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
                let url = shown
                    .drawn
                    .iter()
                    .find(|s| {
                        matches!(s.source,Source::Console{id:i,..} if i==*id)
                            && shown.session.as_ref() == Some(session)
                    })
                    .and_then(|s| s.thumb.as_deref());
                let _ = tx.send(url.map_or_else(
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
                let ctx = ui.ctx().clone();
                runtime.spawn_blocking(move || {
                    let _ = tx.send(local(&path, page));
                    ctx.request_repaint();
                });
            }
            _ => (),
        }
    }
}
impl Page {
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
#[derive(Default)]
pub struct Pane(HashMap<(WindowId, Tab), Page>);
impl pane_router::Pane for Pane {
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
        let mut actions = Actions::take(ui, id, tab);
        let mut scroll = 0.;
        let mut offset = None;
        let height = ui.available_height();
        let old = page.page;
        ui.horizontal_wrapped(|ui| {
            if let Tab::CheckLog { job, .. } = tab {
                ui.strong(&job.name);
                if job.run.is_some() && ui.button("Rerun").clicked() {
                    actions.push(V::Rerun)
                }
            }
            if page.pages > 1 {
                ui.label(format!("{} / {}", page.page + 1, page.pages));
                if ui.button("Previous").clicked() {
                    actions.push(V::PagePrev)
                }
                if ui.button("Next").clicked() {
                    actions.push(V::PageNext)
                }
            }
            let is_markdown =
                matches!(tab, Tab::Viewer(_, p) if FileKind::of(p) == FileKind::Markdown);
            if page.picture.is_some() || (is_markdown && page.text.is_some()) {
                for (label, name, action) in [
                    ("−", "Zoom out", V::ZoomOut),
                    ("Fit", "Reset zoom", V::ZoomFit),
                    ("+", "Zoom in", V::ZoomIn),
                ] {
                    let btn = ui.button(label);
                    crate::a11y::button(&btn, name);
                    if btn.clicked() {
                        actions.push(action)
                    }
                }
                ui.label(format!("{}%", page.zoom.percent()));
            }
            if ui.button("Reload").clicked() {
                actions.push(V::Reload)
            }
        });
        for a in actions {
            match a {
                V::ScrollUp => scroll += 22.,
                V::ScrollDown => scroll -= 22.,
                V::ScrollHalfDown => scroll -= height / 2.,
                V::ScrollHalfUp => scroll += height / 2.,
                V::ScrollTop => offset = Some(0.),
                V::ScrollBottom => offset = Some(f32::MAX),
                V::CopyPath => {
                    if let Tab::Viewer(_, p) = tab {
                        ui.ctx().copy_text(p.display().to_string())
                    }
                }
                V::ZoomIn => page.zoom = page.zoom.zoom_in(),
                V::ZoomOut => page.zoom = page.zoom.zoom_out(),
                V::ZoomFit => page.zoom = Zoom::FIT,
                V::PlayToggle => {
                    page.still = !page.still;
                    page.since = None
                }
                V::PageNext if page.page + 1 < page.pages => page.page += 1,
                V::PagePrev => page.page = page.page.saturating_sub(1),
                V::Reload => *page = Page::default(),
                V::Rerun => {
                    if let Tab::CheckLog { job, .. } = tab
                        && let Some(run) = job.run
                    {
                        draw.out.push(Msg::GitHubAsk(Write::Rerun { run }))
                    }
                }
                V::Close => draw.out.push(Msg::Window(Action::WindowQuit)),
                _ => (),
            }
        }
        if old != page.page {
            page.picture = None;
            page.waiting = None;
            page.error = None;
            offset = Some(0.)
        }
        page.load(ui, draw.state, tab);
        page.play(ui.ctx());
        let mut area = ScrollArea::both().auto_shrink([false, false]);
        let stride = 20. + ui.spacing().item_spacing.y;
        if let Some(at) = page.start.take() {
            offset = Some(log_offset(at, stride, height))
        }
        if let Some(y) = offset {
            area = area.vertical_scroll_offset(y)
        }
        let room = ui.available_size();
        let go = |ui: &mut Ui| {
            if scroll != 0. {
                ui.scroll_with_delta(egui::vec2(0., scroll))
            }
        };
        if let Some(e) = &page.error {
            ui.label(e);
        } else if let Some(texture) = &page.picture {
            area.show(ui, |ui| {
                go(ui);
                let size = fit(texture.resolution_vec2(), room, page.zoom);
                // In the middle of the room it leaves.
                let space = (room - size).max(Vec2::ZERO) / 2.;
                ui.add_space(space.y);
                let picture = egui::Image::new((texture.id(), size)).sense(egui::Sense::click());
                let row = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.add_space(space.x);
                    ui.add(picture)
                });
                let r = row.inner;
                if r.double_clicked()
                    && !matches!(tab,Tab::Viewer(_,p)if FileKind::of(p)==FileKind::Pdf)
                {
                    draw.out.push(Msg::LightboxOpen(tab.clone()))
                }
            });
        } else if let Some(text) = &page.text {
            if matches!(tab,Tab::Viewer(_,p)if FileKind::of(p)==FileKind::Markdown) {
                area.show(ui, |ui| {
                    go(ui);
                    // Its words in a column in the middle.
                    let side = ((room.x - 860.) / 2.).max(16.);
                    ui.add_space(20.);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width((room.x - side * 2.).max(1.));
                            crate::markdown::show(ui, text, markdown_size(page.zoom), draw)
                        });
                    });
                    ui.add_space(20.);
                });
            } else {
                area.show_rows(ui, 20., page.lines.len(), |ui, rows| {
                    go(ui);
                    for i in rows {
                        let line = &text[page.lines[i].clone()];
                        ui.horizontal(|ui| {
                            ui.weak((i + 1).to_string());
                            ui.add(
                                egui::Label::new(egui::RichText::new(line).monospace()).extend(),
                            );
                        });
                    }
                });
            }
        } else {
            ui.spinner();
        }
        true
    }
}
