//! The focused built-in console supplies a grid to the window's GPU layer.
use std::rc::Rc;
use std::sync::Arc;

use felis_grid::image_layout::ImageLayout;
use felis_protocol::ImageId;
use felis_render_core::overlay::PreeditOverlay;
use felis_render_core::palette::{Theme, srgb_to_linear_rgba};
use felis_render_core::{ImageData, ImageSource};
use felis_render_wgpu::{Renderer, SurfaceError};
use felis_shaping::CellMetrics;
use tokio::sync::{Notify, mpsc};
use tsumugi_core::content::Tab;
use tsumugi_core::settings::TerminalRenderer;
use tsumugi_term::{GridFrame, Pane, Rgb, Size};

use super::Reading;
use crate::native_layer::{
    Layer,
    gpu::{Event, Format, Host},
};

#[cfg(test)]
mod tests;

/// The display a window started with `setting` uses for a console set to
/// `renderer`. With `1` the built-in one stands in for all of them, so one
/// window can be compared with another without changing the settings they
/// share.
fn chosen(setting: Option<&str>, renderer: TerminalRenderer) -> TerminalRenderer {
    if setting == Some("1") {
        TerminalRenderer::Builtin
    } else {
        renderer
    }
}

fn setting() -> Option<String> {
    std::env::var("TSUMUGI_BUILTIN_GPU").ok()
}

pub(super) fn renderer(renderer: TerminalRenderer) -> TerminalRenderer {
    chosen(setting().as_deref(), renderer)
}

fn enabled(setting: Option<&str>, renderer: TerminalRenderer, tab: Option<&Tab>) -> bool {
    setting != Some("0")
        && chosen(setting, renderer) == TerminalRenderer::Builtin
        && matches!(tab, Some(Tab::Session(..) | Tab::Terminal(..)))
}

pub(super) fn requested(renderer: TerminalRenderer, tab: Option<&Tab>) -> bool {
    enabled(setting().as_deref(), renderer, tab)
}

fn grid_size([w, h]: [u32; 2], cell: CellMetrics, scale: f64) -> Size {
    Size {
        cols: (w / cell.width.max(1)).clamp(1, 1000) as u16,
        rows: (h / cell.height.max(1)).clamp(1, 1000) as u16,
        cell_width: f64::from(cell.width) / scale,
        cell_height: f64::from(cell.height) / scale,
    }
}

struct NoImages;
impl ImageSource for NoImages {
    fn image_data(&self, _: ImageId) -> Option<ImageData<'_>> {
        None
    }
}

fn theme(frame: &GridFrame) -> Theme {
    let rgb = |c: Rgb| [c.r, c.g, c.b];
    let linear = |c| srgb_to_linear_rgba(rgb(c), 1.0);
    let palette = &frame.palette;
    let mut theme = Theme {
        fg: linear(palette.foreground),
        bg: linear(palette.background),
        cursor: Some(linear(palette.cursor)),
        palette: [None; 256],
    };
    for (slot, colour) in theme.palette.iter_mut().zip(palette.ansi) {
        *slot = Some(rgb(colour));
    }
    for (&index, &colour) in &frame.indexed {
        theme.palette[usize::from(index)] = Some(rgb(colour));
    }
    theme
}

fn painter(
    pane: Arc<Pane>,
    focused: bool,
) -> impl FnMut(&mut Renderer, bool) -> Result<bool, SurfaceError> {
    let layout = ImageLayout::new();
    let mut previous: Option<GridFrame> = None;
    move |renderer, force| {
        let prior = previous.as_ref().filter(|_| !force);
        let Some(frame) = pane.take_grid(prior) else {
            return Ok(false);
        };
        if prior.is_none_or(|old| old.palette != frame.palette || old.indexed != frame.indexed) {
            // Setting the theme also invalidates every cached row. The first
            // frame of a new pane can be clean and the same size as the last.
            renderer.set_theme(&theme(&frame));
        }
        renderer.set_reverse_video(frame.reverse);
        renderer.set_window_focused(focused);
        let cursor = frame.screen.cursor();
        renderer.set_preedit(
            (frame.viewport == 0 && !frame.composed.is_empty()).then(|| PreeditOverlay {
                anchor: (cursor.row, cursor.col),
                text: frame.composed.clone(),
                cursor: None,
            }),
        );
        renderer.render(
            &frame.screen,
            &[],
            &NoImages,
            &layout,
            frame.viewport,
            frame.viewport_max,
        )?;
        previous = Some(frame);
        Ok(true)
    }
}

struct Shown {
    pane: Arc<Pane>,
    format: Format,
    scale: f64,
    focused: bool,
    size: Option<Size>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.pane.watch_grid(None);
    }
}

pub(super) struct Console {
    host: Host,
    events: mpsc::UnboundedReceiver<Event>,
    serial: u64,
    shown: Option<Shown>,
}

impl Console {
    pub(super) fn new(layer: Layer, changed: Rc<Notify>) -> Result<Self, String> {
        let (send, events) = mpsc::unbounded_channel();
        let host = Host::new(layer, changed, send)?;
        Ok(Self {
            host,
            events,
            serial: 0,
            shown: None,
        })
    }

    pub(super) fn showing(&self) -> bool {
        self.host.visible()
    }

    pub(super) fn hide(&mut self) {
        self.shown = None;
        self.host.hide();
    }

    pub(super) fn follow(
        &mut self,
        pane: Arc<Pane>,
        reading: Reading,
        zoom: f64,
        font: &(String, f64, u16),
        focused: bool,
    ) -> Result<Option<Size>, String> {
        if !self.host.can_clip(reading.cover) {
            self.hide();
            return Ok(None);
        }
        let Some((pixels, scale, refresh_millihz)) =
            self.host.place(reading.rect, reading.cover)?
        else {
            if self.shown.take().is_some() {
                self.host.pause();
            }
            return Ok(None);
        };
        let format = Format {
            pixels,
            family: if font.0.is_empty() {
                crate::fonts::FAMILY.into()
            } else {
                font.0.clone()
            },
            weight: font.2,
            font_px: (font.1 * f64::from(scale)) as f32,
            refresh_millihz,
        };
        let scale = f64::from(scale) * zoom;
        if let Some(shown) = &self.shown
            && Arc::ptr_eq(&shown.pane, &pane)
            && shown.format == format
            && shown.scale == scale
            && shown.focused == focused
        {
            return Ok(shown.size);
        }
        self.shown = None;
        self.serial += 1;
        tracing::debug!(serial = self.serial, ?pixels, "GPU layer takes a console");
        let wake = self.host.show(
            self.serial,
            format.clone(),
            Box::new(painter(pane.clone(), focused)),
        );
        pane.watch_grid(Some(&wake));
        wake.notify_one();
        self.shown = Some(Shown {
            pane,
            format,
            scale,
            focused,
            size: None,
        });
        Ok(None)
    }
}

pub(super) async fn next(console: &mut Option<Console>) -> Result<(), String> {
    let Some(console) = console else {
        return std::future::pending().await;
    };
    match console.events.recv().await {
        Some(Event::Presented(serial, cell)) => {
            tracing::debug!(serial, ?cell, "GPU layer drew a console");
            if serial == console.serial
                && let Some(shown) = &mut console.shown
            {
                shown.size = Some(grid_size(shown.format.pixels, cell, shown.scale));
            }
            Ok(())
        }
        Some(Event::Failed(error)) => Err(error),
        None => Err("GPU renderer stopped".into()),
    }
}
