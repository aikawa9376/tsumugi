//! Capturing the screens of the window's machine and choosing a part on a
//! still drawn over the window.
use crate::{client::State, forms::parts, sidebar::Draw, theme};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{
    self, Color32, ColorImage, Id, Order, PointerButton, Pos2, Rect, RichText, Sense, StrokeKind,
    TextureHandle, TextureOptions, pos2, vec2,
};
use std::{sync::mpsc, time::Duration};
use tsumugi_core::{
    attach::Input,
    capture::{Keeping, Stage},
    msg::Msg,
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::{
    annotation::keep_ask,
    link::failure,
    screen_capture::{SETTLE, crop, screens},
};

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

#[derive(Default)]
pub(super) struct Capture {
    stills: Vec<Still>,
    pending: Option<mpsc::Receiver<Result<Vec<image::RgbaImage>, String>>>,
    drag: Option<Drag>,
}

impl Capture {
    pub(super) fn take(&mut self, state: &State, delay: Duration) {
        let (Some(runtime), Some(ctx)) = (&state.runtime, state.context()) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.pending = Some(rx);
        runtime.spawn(async move {
            tokio::time::sleep(delay.max(SETTLE)).await;
            let _ = tx.send(screens().await);
            ctx.request_repaint();
        });
    }

    pub(super) fn drop_stills(&mut self) {
        self.stills.clear();
        self.pending = None;
        self.drag = None;
    }

    pub(super) fn keep(
        &mut self,
        state: &State,
        keeping: Keeping,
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
        let link = state.link.clone();
        let here = state.view.hosts.environment.clone();
        let tab = state.view.content.active().cloned();
        state.background(async move {
            let png = match tokio::task::spawn_blocking(move || crop(&image, part)).await {
                Ok(Ok(png)) => png,
                Ok(Err(text)) => return vec![Msg::Notice(text)],
                Err(error) => return vec![Msg::Notice(error.to_string())],
            };
            let data = STANDARD.encode(png);
            match keeping {
                Keeping::Attachment(input) => {
                    let Some(link) = link else {
                        return vec![Msg::Notice("Host unavailable".into())];
                    };
                    let ask = keep_ask(input, "image/png".into(), data);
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
                    if place.environment != here {
                        return vec![Msg::Notice("This window cannot reach that machine".into())];
                    }
                    let Some(link) = link else {
                        return vec![Msg::Notice("Host unavailable".into())];
                    };
                    let answer = link
                        .ask(Ask::KeepScreenshot {
                            dir: place.worktree,
                            data,
                            label: Some("Capture of the screen".into()),
                            note: None,
                        })
                        .await;
                    match answer {
                        Answer::Done => vec![Msg::Notice("Kept the capture in resources".into())],
                        other => vec![Msg::Notice(failure(other).unwrap_or_else(|| {
                            "The work host returned an unexpected reply".into()
                        }))],
                    }
                }
            }
        });
    }

    fn receive(&mut self, ctx: &egui::Context, out: &mut Vec<Msg>) {
        let Some(rx) = &self.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The capture of the screen ended unexpectedly".into()),
        };
        self.pending = None;
        match result {
            Ok(images) => {
                let sizes = images.iter().map(|i| [i.width(), i.height()]).collect();
                self.stills = images
                    .into_iter()
                    .map(|image| Still {
                        image,
                        texture: None,
                    })
                    .collect();
                self.drag = None;
                out.push(Msg::CaptureTaken(sizes));
                // What the delay brought forward stays behind the stills.
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Err(text) => {
                self.stills.clear();
                self.drag = None;
                out.push(Msg::CaptureFailed(text));
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.receive(ctx, draw.out);
        let Some(tsumugi_core::capture::Capture {
            stage:
                Stage::Choosing {
                    screens,
                    shown,
                    part,
                },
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
                ui.painter()
                    .rect_filled(room, 0., Color32::from_black_alpha(232));

                let bar_height = 44.;
                let bar_rect = Rect::from_min_size(room.min, vec2(room.width(), bar_height));
                ui.painter().rect_filled(bar_rect, 0., theme.var("--panel"));
                ui.painter().line_segment(
                    [bar_rect.left_bottom(), bar_rect.right_bottom()],
                    (1., theme.var("--line")),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(bar_rect.shrink2(vec2(16., 8.))),
                    |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                RichText::new("Drag over the part to keep")
                                    .font(theme::bold(13.))
                                    .color(theme.var("--text")),
                            );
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
                                    if parts::button(
                                        ui,
                                        theme,
                                        parts::Weight::Plain,
                                        "Cancel",
                                        true,
                                    ) {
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
                        .shrink(16.);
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
                    && let Some(pos) = resp.interact_pointer_pos()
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
                    let scrim = Color32::from_black_alpha(128);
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
                    ui.painter()
                        .rect_stroke(sel, 0., (2., theme.accent), StrokeKind::Outside);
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
