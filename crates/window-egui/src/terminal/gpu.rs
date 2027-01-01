use super::*;
use eframe::wgpu::FilterMode;
use felis_protocol::ImageId;
use felis_render_core::SelectionRange;
use felis_render_core::{
    ImageData, ImageSource,
    overlay::{PreeditOverlay, SearchHitSpan, SearchOverlay},
    palette::{Theme, srgb_to_linear_rgba},
};
use felis_render_wgpu::{Renderer, RendererConfig};
use tsumugi_core::settings::Settings;
use tsumugi_term::{GridFrame, HitSpan, ImageFrame, Rgb};
use tsumugi_window_shared::themes::mix;

struct Pixels<'a>(&'a ImageFrame);
impl ImageSource for Pixels<'_> {
    fn image_data(&self, id: ImageId) -> Option<ImageData<'_>> {
        let image = self.0.pixels(id)?;
        Some(ImageData {
            width: image.width,
            height: image.height,
            format: felis_protocol::messages::ImageFormat::Rgba32,
            pixels: &image.rgba,
        })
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

/// Under a match and under the current one. The text keeps its colours, so
/// both stay near the background, whichever that is.
fn marks(palette: &Palette) -> [Rgb; 2] {
    [0.2, 0.42].map(|amount| mix(palette.background, palette.ansi[3], amount))
}

pub(crate) enum Source<'a> {
    Live(&'a Pane, Option<SelectionRange>),
    Editor(Arc<Screen>, &'a Palette, &'a str),
}

// CoreText resolves missing glyphs on demand. Register only in this process
// so that its per-character lookup stays attached to the primary face.
#[cfg(target_os = "macos")]
fn register_bundle() {
    use objc2_foundation::{NSString, NSURL};
    use std::ffi::c_void;

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerRegisterFontsForURL(
            url: *const c_void,
            scope: u32,
            error: *mut *mut c_void,
        ) -> bool;
    }
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        for path in tsumugi_window_shared::installed_fonts::console_faces("", 400) {
            if let Some(path) = path.to_str() {
                let url = NSURL::fileURLWithPath(&NSString::from_str(path));
                // SAFETY: NSURL bridges to CFURL and stays alive through this
                // call. Scope 1 is process-local and the error out-pointer is optional.
                unsafe {
                    CTFontManagerRegisterFontsForURL(
                        std::ptr::from_ref(&*url).cast(),
                        1,
                        std::ptr::null_mut(),
                    );
                }
            }
        }
    });
}

fn features(settings: &Settings) -> Vec<String> {
    let console = &settings.console;
    if !console.ligatures {
        Vec::new()
    } else if console.font_features.is_empty() {
        vec!["calt".into(), "liga".into()]
    } else {
        console.font_features.clone()
    }
}

pub(crate) struct Display {
    editor: Option<Arc<Screen>>,
    pub(super) trail: trail::Trail,
    gpu: RenderState,
    renderer: Renderer,
    pub(super) images: ImageFrame,
    texture: Option<egui::TextureId>,
    pixels: [u32; 2],
    font: f32,
    family: String,
    weight: u16,
    ligatures: bool,
    tags: Vec<String>,
    contrast: f32,
    pub changed: bool,
    pub(super) previous: Option<GridFrame>,
    focused: bool,
    selection: Option<SelectionRange>,
    hits: Vec<HitSpan>,
    marked: bool,
    preedit_cursor: Option<(usize, usize)>,
    blink: Instant,
    visible: bool,
    pub submissions: u64,
}
impl Drop for Display {
    fn drop(&mut self) {
        if let Some(id) = self.texture {
            self.gpu.renderer.write().free_texture(&id);
        }
    }
}
impl Display {
    pub fn matches_font(&self, settings: &Settings) -> bool {
        self.family == settings.font_family
            && self.weight == settings.font_weight
            && self.ligatures == settings.console.ligatures
            && (!self.ligatures || self.tags == settings.console.font_features)
    }

    pub fn new(gpu: &RenderState, font: f32, settings: &Settings) -> Result<Self, String> {
        let family = &settings.font_family;
        #[cfg(target_os = "linux")]
        let primary =
            tsumugi_window_shared::installed_fonts::console_faces(family, settings.font_weight);
        #[cfg(not(target_os = "linux"))]
        let primary = Vec::new();
        #[cfg(target_os = "macos")]
        if family.is_empty() {
            register_bundle();
        }
        let name = if family.is_empty() {
            cfg!(target_os = "macos").then(|| tsumugi_core::fonts::FAMILY.to_owned())
        } else {
            Some(family.clone())
        };
        let renderer = Renderer::new_shared_with_primary(
            gpu.device.clone(),
            gpu.queue.clone(),
            1,
            1,
            RendererConfig {
                font_features: features(settings),
                font_family: name,
                font_size_physical_px: Some(font),
                font_fallbacks: tsumugi_window_shared::installed_fonts::CONSOLE_FALLBACKS
                    .iter()
                    .map(|family| felis_render_wgpu::FaceSpec::named(*family))
                    .collect(),
                hide_scrollbar: true,
                ..Default::default()
            },
            &primary,
        )
        .map_err(|err| err.to_string())?;
        Ok(Self {
            gpu: gpu.clone(),
            editor: None,
            trail: trail::Trail::default(),
            renderer,
            images: ImageFrame::default(),
            texture: None,
            pixels: [0; 2],
            font,
            family: family.clone(),
            weight: settings.font_weight,
            ligatures: settings.console.ligatures,
            tags: settings.console.font_features.clone(),
            contrast: 1.,
            changed: true,
            previous: None,
            focused: false,
            selection: None,
            hits: Vec::new(),
            marked: false,
            preedit_cursor: None,
            blink: Instant::now(),
            visible: true,
            submissions: 0,
        })
    }
    /// Takes the contrast to keep; every row is painted anew for another one.
    pub fn keep_contrast(&mut self, settings: &Settings) {
        let ratio = settings.console.minimum_contrast as f32;
        if self.contrast != ratio {
            self.contrast = ratio;
            self.renderer.set_minimum_contrast(ratio);
            self.previous = None;
        }
    }
    pub fn resize(&mut self, rect: Rect, scale: f32, font: f32) -> Size {
        let pixels = [rect.width(), rect.height()].map(|v| (v * scale).round().max(1.) as u32);
        self.changed = self.pixels != pixels || self.font != font;
        if self.changed {
            self.pixels = pixels;
            self.previous = None;
            if self.font != font {
                self.renderer.reload_font_size(font);
                self.font = font;
            }
            self.renderer.resize(pixels[0], pixels[1]);
            if let Some(view) = self.renderer.sample_view() {
                let mut painter = self.gpu.renderer.write();
                if let Some(id) = self.texture {
                    painter.update_egui_texture_from_wgpu_texture(
                        &self.gpu.device,
                        &view,
                        FilterMode::Nearest,
                        id,
                    );
                } else {
                    self.texture = Some(painter.register_native_texture(
                        &self.gpu.device,
                        &view,
                        FilterMode::Nearest,
                    ));
                }
            }
        }
        let c = self.renderer.cell_metrics();
        dimensions(pixels, [c.width, c.height], scale)
    }
    pub(super) fn cell_px(&self) -> (f32, f32) {
        let c = self.renderer.cell_metrics();
        (c.width as f32, c.height as f32)
    }

    /// The matches of a search to draw with the next frame.
    pub(super) fn mark(&mut self, hits: Vec<HitSpan>) {
        if self.hits == hits {
            return;
        }
        let spans = hits.iter().map(|hit| SearchHitSpan {
            row: hit.row,
            col_start: hit.start,
            col_end: hit.end,
            is_current: hit.current,
        });
        // With no label the renderer draws no bar of its own.
        self.renderer
            .set_search_overlay((!hits.is_empty()).then(|| SearchOverlay {
                label: String::new(),
                visible_hits: spans.collect(),
            }));
        self.hits = hits;
        self.marked = true;
    }

    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        source: Source<'_>,
        focus: Option<&crate::focus_trail::Frame>,
        console: &tsumugi_core::settings::ConsoleSettings,
        preedit_cursor: Option<(usize, usize)>,
    ) -> Result<(), String> {
        let focused = focus.is_some();
        let selection = match &source {
            Source::Live(_, sel) => *sel,
            Source::Editor(..) => None,
        };
        let switch = self.editor.is_some() != matches!(&source, Source::Editor(..));
        let force = switch
            || self.focused != focused
            || self.selection != selection
            || self.preedit_cursor != preedit_cursor;
        if switch {
            self.previous = None;
        }
        if self.previous.is_none() {
            self.trail = trail::Trail::default();
        }
        let cell = self.cell_px();
        let prior = self.previous.as_ref().filter(|_| !force);
        let next = match source {
            Source::Live(p, _) => {
                self.editor = None;
                p.take_grid_with_images(prior, cell, &mut self.images)
            }
            Source::Editor(screen, palette, text) => {
                if switch {
                    self.images = ImageFrame::default();
                }
                let changed = prior.is_none_or(|old| {
                    old.composed != text
                        || old.palette.foreground != palette.foreground
                        || old.palette.cursor != palette.cursor
                        || old.palette.ansi != palette.ansi
                }) || self
                    .editor
                    .as_ref()
                    .is_none_or(|old| !Arc::ptr_eq(old, &screen) && **old != *screen);
                let frame = changed.then(|| grid::frame(&screen, palette, text));
                self.editor = Some(screen);
                frame
            }
        };
        let dirty = next.is_some();
        if let Some(frame) = next {
            if prior.is_none_or(|old| old.palette != frame.palette || old.indexed != frame.indexed)
            {
                self.renderer.set_theme(&theme(&frame));
                let marks = marks(&frame.palette);
                self.renderer.set_search_colors(Some(
                    marks.map(|c| srgb_to_linear_rgba([c.r, c.g, c.b], 1.0)),
                ));
            }
            self.renderer.set_reverse_video(frame.reverse);
            self.renderer.set_window_focused(focused);
            self.renderer.set_selection(selection);
            let c = frame.screen.cursor();
            self.renderer
                .set_preedit(
                    (frame.viewport == 0 && !frame.composed.is_empty()).then(|| PreeditOverlay {
                        anchor: (c.row, c.col),
                        text: frame.composed.clone(),
                        cursor: preedit_cursor,
                    }),
                );
            self.previous = Some(frame);
            self.focused = focused;
            self.selection = selection;
            self.preedit_cursor = preedit_cursor;
            self.blink = Instant::now();
        }
        let Some(frame) = &self.previous else {
            return Ok(());
        };
        let mut visible = true;
        if console.cursor_blink
            && focused
            && frame.viewport == 0
            && frame.screen.cursor_blink()
            && frame.screen.cursor().visible
        {
            let ms = self.blink.elapsed().as_millis() as u64;
            visible = ms % 1000 < 500;
            ui.ctx()
                .request_repaint_after(Duration::from_millis(500 - ms % 500));
        }
        if dirty || self.images.changed || self.marked || visible != self.visible {
            self.marked = false;
            self.visible = visible;
            self.renderer.set_cursor_blink_visible(visible);
            self.renderer
                .render(
                    &frame.screen,
                    &self.images.dirty,
                    &Pixels(&self.images),
                    &self.images.layout,
                    frame.viewport,
                    frame.viewport_max,
                )
                .map_err(|err| err.to_string())?;
            self.submissions += 1;
        }
        let id = self.texture.ok_or("Terminal texture is unavailable")?;
        ui.painter().image(
            id,
            rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        self.trail.paint(
            ui,
            rect,
            frame,
            focused && preedit_cursor.is_none() && crate::motion::enabled(ui, console.cursor_trail),
            self.editor.is_none(),
            focus,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_over_a_match_can_be_read_on_a_light_and_on_a_dark_ground() {
        let light = |c: Rgb| {
            let [r, g, b, _] = srgb_to_linear_rgba([c.r, c.g, c.b], 1.0);
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let contrast = |a, b| {
            let (a, b) = (light(a), light(b));
            a.max(b) / a.min(b)
        };
        let day = Palette::from_ghostty(
            "palette = 3=#ac5402\nbackground = #f6f2ee\nforeground = #3d2b5a",
        )
        .unwrap();
        for palette in [Palette::default(), day] {
            let [hit, current] = marks(&palette);
            assert!(contrast(palette.foreground, hit) >= 4.5);
            assert!(contrast(palette.foreground, current) >= 3.);
            assert!(contrast(hit, current) >= 1.3);
            assert!(contrast(palette.background, hit) >= 1.15);
        }
    }

    #[test]
    fn console_ligatures_switch_between_default_custom_and_unshaped_runs() {
        let mut settings = Settings::default();
        assert_eq!(features(&settings), ["calt", "liga"]);
        settings.console.font_features = vec!["ss01".into()];
        assert_eq!(features(&settings), ["ss01"]);
        settings.console.ligatures = false;
        assert!(features(&settings).is_empty());
    }
}
