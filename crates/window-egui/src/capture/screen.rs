//! Capturing or recording a part of the window's machine's desktop, selected
//! on it where the system lets it, else chosen on a still drawn over the window.
use crate::{client::State, forms::parts, sidebar::Draw, theme};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{
    self, Color32, ColorImage, Id, Order, PointerButton, Pos2, Rect, RichText, Sense, StrokeKind,
    TextureHandle, TextureOptions, pos2, vec2,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tsumugi_core::{
    attach::Input,
    capture::{Keeping, MOST_RECORDING, Stage},
    content::Tab,
    msg::Msg,
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::{
    annotation::keep_ask,
    contact_sheet::{Sheet, compose},
    link::failure,
    screen_capture::{
        CaptureRegion, ClipSelection, SETTLE, Selection, Shot, capture_interactive, capture_region,
        crop, record, screens, select_clip, select_region,
    },
};

const NO_CLIP: &str = "Recording a clip of the screen is not available on this desktop";

struct Still {
    image: image::RgbaImage,
    texture: Option<TextureHandle>,
}

/// Where the still of a screen is drawn in the window, and at what scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    left: f64,
    top: f64,
    scale: f64,
}

impl Drawn {
    /// The pixel of the screen under `pos` in the window.
    fn pixel(self, pos: Pos2) -> [f64; 2] {
        [
            (f64::from(pos.x) - self.left) / self.scale,
            (f64::from(pos.y) - self.top) / self.scale,
        ]
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Drag {
    from: [f64; 2],
    still: Drawn,
}

/// What the capture under way says, in order.
enum Told {
    Counting {
        deadline: Instant,
        length: Duration,
        region: Option<CaptureRegion>,
    },
    Counted,
    Recording {
        deadline: Instant,
        length: Duration,
    },
    Composing,
    Composed(Sheet),
    Shot(image::RgbaImage),
    Screens(Vec<image::RgbaImage>),
    Cancelled,
    Failed(String),
}

/// How what is kept in a project's resources is called.
struct Named {
    label: &'static str,
    kept: &'static str,
}

const CAPTURE: Named = Named {
    label: "Capture of the screen",
    kept: "Kept the capture in resources",
};

const CLIP: Named = Named {
    label: "Clip of the screen",
    kept: "Kept the clip in resources",
};

/// Keep the image `make` gives, its type and bytes, as `keeping` says.
fn hand_over(
    state: &State,
    keeping: Keeping,
    tab: Option<Tab>,
    named: Named,
    make: impl FnOnce() -> Result<(&'static str, Vec<u8>), String> + Send + 'static,
) {
    let environment = match &keeping {
        // The prompt is of the tab the capture was asked from.
        Keeping::Attachment(Input::Prompt) => state.view.hosts.environment_of(tab.as_ref()).clone(),
        Keeping::Attachment(input) => state.input_environment(*input),
        Keeping::Resource(place) => place.environment.clone(),
    };
    let link = state.link_in(&environment).cloned();
    state.background(async move {
        let (mime, bytes) = match tokio::task::spawn_blocking(make).await {
            Ok(Ok(made)) => made,
            Ok(Err(text)) => return vec![Msg::Notice(text)],
            Err(error) => return vec![Msg::Notice(error.to_string())],
        };
        let data = STANDARD.encode(bytes);
        let Some(link) = link else {
            return vec![Msg::Notice("Host unavailable".into())];
        };
        match keeping {
            Keeping::Attachment(input) => {
                let ask = keep_ask(input, mime.into(), data);
                match link.ask(ask).await {
                    Answer::Kept { path } if input == Input::Prompt => {
                        vec![Msg::PromptAttach {
                            tab,
                            paths: vec![path],
                        }]
                    }
                    Answer::Kept { path } => vec![Msg::Attach {
                        into: input,
                        paths: vec![path],
                    }],
                    other => vec![Msg::Notice(failure(other).unwrap_or_else(|| {
                        "The work host returned an unexpected reply".into()
                    }))],
                }
            }
            Keeping::Resource(place) => {
                let answer = link
                    .ask(Ask::KeepScreenshot {
                        dir: place.worktree,
                        data,
                        label: Some(named.label.into()),
                        note: None,
                    })
                    .await;
                match answer {
                    Answer::Done => vec![Msg::Notice(named.kept.into())],
                    other => vec![Msg::Notice(failure(other).unwrap_or_else(|| {
                        "The work host returned an unexpected reply".into()
                    }))],
                }
            }
        }
    });
}

/// Where a capture's task says what it does, waking the window, and where the
/// window reads it.
fn channel(state: &State) -> Option<(impl Fn(Told) + Send + Sync + use<>, mpsc::Receiver<Told>)> {
    let ctx = state.context()?.clone();
    let (tx, told) = mpsc::channel();
    let tell = move |came: Told| {
        let _ = tx.send(came);
        ctx.request_repaint();
    };
    Some((tell, told))
}

/// A capture under way on the runtime, ended with the selection it runs when
/// let go.
struct Pending {
    id: u64,
    told: mpsc::Receiver<Told>,
    task: tokio::task::JoinHandle<()>,
    /// Ends the recording the task runs.
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(delay: Duration, tell: impl Fn(Told) + Send + Sync) {
    // The menu that asked for it is drawn away first.
    tokio::time::sleep(SETTLE).await;
    let came = if delay.is_zero() {
        now().await
    } else {
        later(delay, &tell).await
    };
    tell(came.unwrap_or_else(Told::Failed));
}

/// What a clip records: a part still to be selected, or one chosen already.
async fn run_clip(
    region: Option<CaptureRegion>,
    stop: oneshot::Receiver<()>,
    tell: impl Fn(Told) + Send + Sync,
) {
    // The menu or the still that asked for it is drawn away first.
    tokio::time::sleep(SETTLE).await;
    let came = clip(region, stop, &tell).await;
    tell(came.unwrap_or_else(Told::Failed));
}

async fn clip(
    region: Option<CaptureRegion>,
    stop: oneshot::Receiver<()>,
    tell: &(impl Fn(Told) + Send + Sync),
) -> Result<Told, String> {
    let region = match region {
        Some(region) => region,
        None => match select_clip().await? {
            ClipSelection::Selected(region) => {
                // The compositor fades slurp's dim layer out.
                tokio::time::sleep(SETTLE).await;
                region
            }
            ClipSelection::Still(image) => return Ok(Told::Screens(vec![image])),
            ClipSelection::Cancelled => return Ok(Told::Cancelled),
            ClipSelection::Unavailable => return Err(NO_CLIP.into()),
        },
    };
    tell(Told::Recording {
        deadline: Instant::now() + MOST_RECORDING,
        length: MOST_RECORDING,
    });
    let recording = record(move || capture_region(region), stop, MOST_RECORDING).await?;
    tell(Told::Composing);
    let sheet = tokio::task::spawn_blocking(move || {
        compose(
            recording.frames,
            recording.duration.as_millis() as u64,
            recording.source,
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Told::Composed(sheet))
}

async fn now() -> Result<Told, String> {
    Ok(match capture_interactive().await? {
        Shot::Taken(image) => Told::Shot(image),
        Shot::Cancelled => Told::Cancelled,
        Shot::Unavailable => Told::Screens(screens().await?),
    })
}

/// The part is selected first, so that what is opened while the delay goes by
/// stays open for the picture.
async fn later(delay: Duration, tell: &(impl Fn(Told) + Send + Sync)) -> Result<Told, String> {
    let region = match select_region().await? {
        Selection::Selected(region) => Some(region),
        Selection::Cancelled => return Ok(Told::Cancelled),
        Selection::Unavailable => None,
    };
    tell(Told::Counting {
        deadline: Instant::now() + delay,
        length: delay,
        region,
    });
    tokio::time::sleep(delay).await;
    tell(Told::Counted);
    // The countdown in the header is drawn away first.
    tokio::time::sleep(SETTLE).await;
    if let Some(region) = region {
        match capture_region(region).await {
            Ok(image) => return Ok(Told::Shot(image)),
            // A compositor grim cannot capture may still have a portal.
            Err(error) => eprintln!("{error}"),
        }
    }
    Ok(Told::Screens(screens().await?))
}

#[derive(Default)]
pub(super) struct Capture {
    stills: Vec<Still>,
    pending: Option<Pending>,
    /// The sheet of a recording, until it is kept.
    sheet: Option<Sheet>,
    drag: Option<Drag>,
}

impl Capture {
    pub(super) fn take(&mut self, state: &State, id: u64, delay: Duration) {
        let (Some(runtime), Some((tell, told))) = (&state.runtime, channel(state)) else {
            return;
        };
        let task = runtime.spawn(run(delay, tell));
        self.pending = Some(Pending {
            id,
            told,
            task,
            stop: None,
        });
    }

    /// Record `region`, or the part to be selected.
    pub(super) fn record(&mut self, state: &State, id: u64, region: Option<CaptureRegion>) {
        let (Some(runtime), Some((tell, told))) = (&state.runtime, channel(state)) else {
            return;
        };
        let (stop, stopped) = oneshot::channel();
        let task = runtime.spawn(run_clip(region, stopped, tell));
        self.pending = Some(Pending {
            id,
            told,
            task,
            stop: Some(stop),
        });
    }

    /// Record `part` of the still of screen `screen`, which only an X server
    /// gives, its one picture starting where its coordinates do.
    pub(super) fn record_part(
        &mut self,
        state: &State,
        id: u64,
        screen: usize,
        part: [u32; 4],
        out: &mut Vec<Msg>,
    ) {
        if screen >= self.stills.len() {
            out.push(Msg::CaptureFailed(
                "The capture of the screen is gone".into(),
            ));
            return;
        }
        self.stills.clear();
        self.drag = None;
        let [x, y, width, height] = part;
        self.record(
            state,
            id,
            Some(CaptureRegion {
                x: x as i32,
                y: y as i32,
                width,
                height,
            }),
        );
    }

    pub(super) fn stop(&mut self, id: u64) {
        if let Some(stop) = self
            .pending
            .as_mut()
            .filter(|pending| pending.id == id)
            .and_then(|pending| pending.stop.take())
        {
            let _ = stop.send(());
        }
    }

    pub(super) fn drop_stills(&mut self) {
        self.stills.clear();
        self.pending = None;
        self.sheet = None;
        self.drag = None;
    }

    pub(super) fn keep(
        &mut self,
        state: &State,
        keeping: Keeping,
        tab: Option<Tab>,
        screen: usize,
        part: [u32; 4],
        out: &mut Vec<Msg>,
    ) {
        let image = (screen < self.stills.len()).then(|| self.stills.swap_remove(screen).image);
        self.stills.clear();
        self.drag = None;
        let Some(image) = image else {
            out.push(Msg::Notice("The capture of the screen is gone".into()));
            return;
        };
        hand_over(state, keeping, tab, CAPTURE, move || {
            Ok(("image/png", crop(&image, part)?))
        });
    }

    pub(super) fn keep_clip(
        &mut self,
        state: &State,
        keeping: Keeping,
        tab: Option<Tab>,
        out: &mut Vec<Msg>,
    ) {
        let Some(sheet) = self.sheet.take() else {
            out.push(Msg::Notice("The clip of the screen is gone".into()));
            return;
        };
        hand_over(state, keeping, tab, CLIP, move || {
            Ok((sheet.mime, sheet.data))
        });
    }

    pub(super) fn receive(&mut self, ctx: &egui::Context, out: &mut Vec<Msg>) {
        while let Some(pending) = &self.pending {
            let id = pending.id;
            let told = match pending.told.try_recv() {
                Ok(told) => told,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Told::Failed("The capture of the screen ended unexpectedly".into()),
            };
            match told {
                Told::Counting {
                    deadline,
                    length,
                    region,
                } => {
                    super::set_deadline(ctx, deadline);
                    out.push(Msg::CaptureCounting { id, length, region });
                }
                Told::Counted => out.push(Msg::CaptureCounted { id }),
                Told::Recording { deadline, length } => {
                    super::set_deadline(ctx, deadline);
                    out.push(Msg::CaptureRecording { id, length });
                }
                Told::Composing => out.push(Msg::CaptureComposing { id }),
                Told::Composed(sheet) => {
                    self.pending = None;
                    self.sheet = Some(sheet);
                    out.push(Msg::CaptureComposed { id });
                }
                Told::Shot(image) => {
                    self.pending = None;
                    let size = [image.width(), image.height()];
                    self.hold(vec![image]);
                    out.push(Msg::CaptureShot { id, size });
                }
                Told::Screens(images) => {
                    self.pending = None;
                    let sizes = images.iter().map(|i| [i.width(), i.height()]).collect();
                    self.hold(images);
                    out.push(Msg::CaptureTaken(sizes));
                    // What the delay brought forward stays behind the stills.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Told::Cancelled => {
                    self.pending = None;
                    out.push(Msg::CaptureCancel);
                }
                Told::Failed(text) => {
                    self.pending = None;
                    self.hold(Vec::new());
                    out.push(Msg::CaptureFailed(text));
                }
            }
        }
    }

    fn hold(&mut self, images: Vec<image::RgbaImage>) {
        self.stills = images
            .into_iter()
            .map(|image| Still {
                image,
                texture: None,
            })
            .collect();
        self.drag = None;
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        let Some(tsumugi_core::capture::Capture {
            stage:
                Stage::Choosing {
                    screens,
                    shown,
                    part,
                },
            clip,
            ..
        }) = &draw.state.view.overlays.capture
        else {
            return;
        };
        let Some(&size) = screens.get(*shown) else {
            return;
        };
        let count = screens.len();
        let shown_index = *shown;
        let part = *part;
        let asked = if *clip {
            "Drag over the part to record"
        } else {
            "Drag over the part to keep"
        };
        let Some(still) = self.stills.get_mut(shown_index) else {
            return;
        };
        let tex_id = still
            .texture
            .get_or_insert_with(|| {
                let image = ColorImage::from_rgba_unmultiplied(
                    [still.image.width() as usize, still.image.height() as usize],
                    still.image.as_raw(),
                );
                ctx.load_texture(
                    format!("screen-capture-{shown_index}"),
                    image,
                    TextureOptions::LINEAR,
                )
            })
            .id();

        let room = ctx.content_rect();
        let theme = draw.theme;
        let area = egui::Area::new(Id::unique("screen-capture"))
            .order(Order::Foreground)
            .fixed_pos(room.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(room.size());
                ui.set_max_size(room.size());
                ui.painter().rect_filled(room, 0., theme.var("--scrim"));

                let bar_height = 36.;
                let bar_rect = Rect::from_min_size(room.min, vec2(room.width(), bar_height));
                ui.painter().rect_filled(bar_rect, 0., theme.var("--panel"));
                ui.painter().line_segment(
                    [bar_rect.left_bottom(), bar_rect.right_bottom()],
                    (1., theme.var("--line-strong")),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        bar_rect.min + vec2(14., 4.),
                        bar_rect.max - vec2(10., 4.),
                    )),
                    |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(RichText::new(asked).size(12.).color(theme.var("--text")));
                            ui.add_space(12.);
                            theme::keycap(ui, "Enter", theme);
                            ui.colored_label(theme.var("--text-2"), "the whole screen");
                            if count > 1 {
                                ui.add_space(6.);
                                theme::keycap(ui, "Tab", theme);
                                ui.colored_label(theme.var("--text-2"), "the next screen");
                            }
                            ui.add_space(6.);
                            theme::keycap(ui, "Esc", theme);
                            ui.colored_label(theme.var("--text-2"), "keep nothing");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if parts::compact(ui, theme, "Cancel", true).clicked() {
                                        draw.out.push(Msg::CaptureCancel);
                                    }
                                    if count > 1 {
                                        ui.add_space(8.);
                                        ui.colored_label(
                                            theme.var("--text-2"),
                                            format!("Screen {} of {count}", shown_index + 1),
                                        );
                                    }
                                },
                            );
                        });
                    },
                );

                let stage_rect =
                    Rect::from_min_max(pos2(room.left(), room.top() + bar_height), room.max)
                        .shrink(12.);
                let (img_rect, scale) = fit_rect(stage_rect, size);
                if img_rect.width() <= 0. || img_rect.height() <= 0. {
                    return;
                }
                ui.painter().image(
                    tex_id,
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                ui.painter().rect_stroke(
                    img_rect,
                    0.,
                    (1., theme.var("--line-strong")),
                    StrokeKind::Outside,
                );

                let resp = ui.interact(
                    img_rect,
                    Id::unique("screen-capture-stage"),
                    Sense::click_and_drag(),
                );
                let drawn = Drawn {
                    left: f64::from(img_rect.left()),
                    top: f64::from(img_rect.top()),
                    scale: f64::from(scale),
                };
                if resp.drag_started_by(PointerButton::Primary)
                    && let Some(pos) = ui.input(|i| i.pointer.press_origin())
                {
                    self.drag = Some(Drag {
                        from: drawn.pixel(pos),
                        still: drawn,
                    });
                }
                if let Some(drag) = self.drag {
                    if resp.drag_stopped_by(PointerButton::Primary) {
                        if let Some(pos) = resp
                            .interact_pointer_pos()
                            .or_else(|| ctx.pointer_latest_pos())
                        {
                            draw.out.push(Msg::CaptureDrag {
                                from: drag.from,
                                to: drag.still.pixel(pos),
                                done: true,
                            });
                        }
                        self.drag = None;
                    } else if resp.dragged_by(PointerButton::Primary)
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        draw.out.push(Msg::CaptureDrag {
                            from: drag.from,
                            to: drag.still.pixel(pos),
                            done: false,
                        });
                    }
                }

                if let Some([l, t, w, h]) = part {
                    let sel = Rect::from_min_size(
                        pos2(
                            img_rect.left() + l as f32 * scale,
                            img_rect.top() + t as f32 * scale,
                        ),
                        vec2(w as f32 * scale, h as f32 * scale),
                    )
                    .intersect(img_rect);
                    let scrim = Color32::from_black_alpha(115);
                    // Dim the four bands outside the chosen region.
                    ui.painter().rect_filled(
                        Rect::from_min_max(img_rect.min, pos2(img_rect.right(), sel.top())),
                        0.,
                        scrim,
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_max(pos2(img_rect.left(), sel.bottom()), img_rect.max),
                        0.,
                        scrim,
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_max(
                            pos2(img_rect.left(), sel.top()),
                            pos2(sel.left(), sel.bottom()),
                        ),
                        0.,
                        scrim,
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_max(
                            pos2(sel.right(), sel.top()),
                            pos2(img_rect.right(), sel.bottom()),
                        ),
                        0.,
                        scrim,
                    );
                    ui.painter().rect_stroke(
                        sel,
                        0.,
                        (2., theme.var("--focus-line")),
                        StrokeKind::Outside,
                    );
                }
            });
        crate::a11y::dialog(&area.response, "Capture screen");
    }
}

/// Centers a screen of `size` inside `room` without distorting aspect ratio.
fn fit_rect(room: Rect, size: [u32; 2]) -> (Rect, f32) {
    let (w, h) = (size[0] as f32, size[1] as f32);
    if w <= 0. || h <= 0. || room.width() <= 0. || room.height() <= 0. {
        return (Rect::NOTHING, 1.);
    }
    let scale = (room.width() / w).min(room.height() / h);
    let fitted = vec2(w * scale, h * scale);
    (Rect::from_center_size(room.center(), fitted), scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_maps_window_points_to_screen_pixels() {
        let drawn = Drawn {
            left: 100.,
            top: 50.,
            scale: 0.5,
        };
        assert_eq!(drawn.pixel(pos2(100., 50.)), [0., 0.]);
        assert_eq!(drawn.pixel(pos2(200., 100.)), [200., 100.]);
    }

    #[test]
    fn fit_rect_preserves_aspect_ratio_inside_stage() {
        let room = Rect::from_min_size(pos2(0., 0.), vec2(800., 600.));
        let (fitted, scale) = fit_rect(room, [1600, 800]);
        assert!((scale - 0.5).abs() < 1e-5);
        assert!((fitted.width() - 800.).abs() < 1e-3);
        assert!((fitted.height() - 400.).abs() < 1e-3);
        assert!((fitted.center().y - 300.).abs() < 1e-3);
    }
}
