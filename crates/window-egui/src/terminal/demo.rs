//! An isolated, damage-driven terminal for measuring same-frame composition.
use std::time::Duration;

use eframe::{egui, egui_wgpu::RenderState, wgpu::FilterMode};
use felis_grid::{Grid, image_layout::ImageLayout};
use felis_protocol::ImageId;
use felis_render_core::{ImageData, ImageSource};
use felis_render_wgpu::{DEFAULT_FONT_SIZE_LOGICAL_PX, Renderer, RendererConfig};
use felis_vt::Parser;

struct NoImages;
impl ImageSource for NoImages {
    fn image_data(&self, _: ImageId) -> Option<ImageData<'_>> {
        None
    }
}

struct Clock {
    rate: u32,
    emitted: u64,
    paused: Option<Duration>,
    stopped: Duration,
}

impl Clock {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            emitted: 0,
            paused: None,
            stopped: Duration::ZERO,
        }
    }

    fn toggle(&mut self, now: Duration) {
        if let Some(start) = self.paused.take() {
            self.stopped += now - start;
        } else {
            self.paused = Some(now);
        }
    }

    fn advance(&mut self, now: Duration) -> u64 {
        if self.paused.is_some() {
            return 0;
        }
        let due =
            1 + ((now - self.stopped).as_nanos() * u128::from(self.rate) / 1_000_000_000) as u64;
        let lines = due.saturating_sub(self.emitted);
        self.emitted = due;
        lines
    }

    fn delay(&self, now: Duration) -> Option<Duration> {
        self.paused.is_none().then(|| {
            let next = (u128::from(self.emitted) * 1_000_000_000).div_ceil(u128::from(self.rate));
            Duration::from_nanos(next as u64).saturating_sub(now - self.stopped)
        })
    }
}

pub struct Demo {
    renderer: Renderer,
    grid: Grid,
    layout: ImageLayout,
    texture: Option<egui::TextureId>,
    size: [u32; 2],
    scale: f32,
    clock: Clock,
    error: Option<String>,
    pub frames: u64,
}

impl Demo {
    pub fn new(gpu: &RenderState, rate: u32) -> Result<Self, felis_render_wgpu::RendererError> {
        let renderer = Renderer::new_shared(
            gpu.device.clone(),
            gpu.queue.clone(),
            1,
            1,
            RendererConfig::default(),
        )?;
        Ok(Self {
            renderer,
            grid: Grid::new(1, 1),
            layout: ImageLayout::new(),
            texture: None,
            size: [0, 0],
            scale: 1.,
            clock: Clock::new(rate),
            error: None,
            frames: 0,
        })
    }

    fn resize(&mut self, gpu: &RenderState, size: [u32; 2], scale: f32) {
        self.size = size;
        if scale != self.scale {
            self.renderer
                .reload_font_size(DEFAULT_FONT_SIZE_LOGICAL_PX * scale);
            self.scale = scale;
        }
        let [width, height] = size;
        self.renderer.resize(width, height);
        let cell = self.renderer.cell_metrics();
        self.grid.resize(
            (height / cell.height.max(1)).max(1) as u16,
            (width / cell.width.max(1)).max(1) as u16,
        );
        let Some(view) = self.renderer.sample_view() else {
            self.error = Some("Terminal texture is unavailable".into());
            return;
        };
        let mut painter = gpu.renderer.write();
        if let Some(id) = self.texture {
            painter.update_egui_texture_from_wgpu_texture(
                &gpu.device,
                &view,
                FilterMode::Nearest,
                id,
            );
        } else {
            self.texture =
                Some(painter.register_native_texture(&gpu.device, &view, FilterMode::Nearest));
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, gpu: &RenderState, now: Duration) {
        if let Some(error) = &self.error {
            ui.label(error.as_str());
            return;
        }
        ui.menu_button("Terminal", |ui| {
            ui.label(format!("{} lines/s", self.clock.rate));
            let label = if self.clock.paused.is_some() {
                "Resume"
            } else {
                "Pause"
            };
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(label).size(13.))
                        .frame(false)
                        .corner_radius(6)
                        .min_size(egui::vec2(0., 28.)),
                )
                .clicked()
            {
                self.clock.toggle(now);
                ui.close();
            }
        });
        let rect = ui.available_rect_before_wrap();
        if !ui.is_visible() || !rect.is_positive() || !ui.is_rect_visible(rect) {
            return;
        }
        let scale = ui.ctx().pixels_per_point();
        let size = [rect.width(), rect.height()].map(|d| (d * scale).round().max(1.) as u32);
        let resized = self.size != size || self.scale != scale;
        if resized {
            self.resize(gpu, size, scale);
        }
        let lines = self.clock.advance(now);
        if resized || lines > 0 {
            // Skip output that would already have scrolled away after a long suspension.
            let end = self.clock.emitted;
            let first = end - lines.min(u64::from(size[1]));
            let scrolled = self.grid.scroll_seq();
            let mut parser = Parser::new();
            for n in first..end {
                let line = format!(
                    "\x1b[{}m{n:08}   Tsumugi   日本語   shared GPU terminal\x1b[0m\r\n",
                    31 + n % 6
                );
                parser.advance(&mut self.grid, line.as_bytes());
            }
            // A grid tells a scroll apart from the rows it wrote; a session's
            // shadow marks the moved rows itself.
            if self.grid.scroll_seq() != scrolled {
                self.grid.damage_mut().mark_all();
            }
            if let Err(e) =
                self.renderer
                    .render(self.grid.screen(), &[], &NoImages, &self.layout, 0, 0)
            {
                self.error = Some(e.to_string());
                ui.ctx().request_repaint();
                return;
            }
            self.grid.damage_mut().clear();
            self.frames += 1;
        }
        if let Some(id) = self.texture {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
        if let Some(delay) = self.clock.delay(now) {
            ui.ctx().request_repaint_after(delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_paint_in_the_same_tick_needs_no_terminal_work() {
        let mut clock = Clock::new(60);
        assert_eq!(clock.advance(Duration::ZERO), 1);
        assert_eq!(clock.advance(Duration::from_millis(16)), 0);
        assert_eq!(clock.advance(Duration::from_millis(17)), 1);
        assert_eq!(clock.advance(Duration::from_millis(50)), 2);
    }

    #[test]
    fn paused_output_does_not_build_a_backlog() {
        let mut clock = Clock::new(10);
        clock.advance(Duration::ZERO);
        clock.toggle(Duration::from_millis(50));
        assert_eq!(clock.advance(Duration::from_secs(60)), 0);
        assert_eq!(clock.delay(Duration::from_secs(60)), None);
        clock.toggle(Duration::from_secs(60));
        assert_eq!(clock.advance(Duration::from_secs(60)), 0);
        assert_eq!(clock.advance(Duration::from_millis(60050)), 1);
    }
}
