use super::*;
use felis_grid::image_layout::ImageDraw;
use tsumugi_term::{Drawn, ImageFrame};

fn web(uri: &str) -> bool {
    (uri.starts_with("https://") || uri.starts_with("http://"))
        && !uri.chars().any(char::is_whitespace)
}
pub(super) fn link(screen: &felis_grid::ScreenBuffer, (row, col): (u16, u16)) -> Option<String> {
    let cell = screen.cell(row, col)?;
    if let Some(id) = cell.link {
        let uri = screen.hyperlink(id)?.uri.as_str();
        return web(uri).then(|| uri.to_owned());
    }
    let chars = screen.row_cells(row)?;
    let plain = |c: &felis_grid::Cell| match c.grapheme {
        felis_grid::Grapheme::Ascii(b) if b.is_ascii_graphic() => Some(b as char),
        felis_grid::Grapheme::Char(c) if !c.is_whitespace() => Some(c),
        _ => None,
    };
    plain(cell)?;
    let at = col as usize;
    let start = chars[..at]
        .iter()
        .rposition(|c| plain(c).is_none())
        .map_or(0, |n| n + 1);
    let token = chars[start..].iter().map_while(plain).collect::<String>();
    let uri = token.trim_matches(['(', ')', '<', '>', '"', '\'', '.', ',']);
    web(uri).then(|| uri.to_owned())
}

fn hit([x, y, w, h]: [f32; 4], at: egui::Vec2) -> bool {
    (x..x + w).contains(&at.x) && (y..y + h).contains(&at.y)
}

fn crop([width, height]: [u32; 2], [x, y, w, h]: [f32; 4]) -> Rect {
    let unit = vec2(width.max(1) as f32, height.max(1) as f32);
    Rect::from_min_size((vec2(x, y) / unit).to_pos2(), vec2(w, h) / unit)
}

#[derive(Default)]
pub(super) struct Images {
    pub dirty: Arc<AtomicBool>,
    reader: Option<Overlay>,
}

#[derive(Default)]
struct Overlay {
    frame: ImageFrame,
    placements: Vec<ImageDraw>,
    textures: HashMap<u64, egui::TextureHandle>,
    offset: egui::Vec2,
}

impl Images {
    pub(super) fn at<'a>(
        &'a self,
        live: &'a ImageFrame,
        point: egui::Vec2,
        clicked: bool,
    ) -> Option<(&'a Drawn, f32)> {
        let (frame, point) = match &self.reader {
            Some(reader) => (&reader.frame, point - reader.offset),
            None => (live, point),
        };
        let layout = &frame.layout;
        let draw = layout
            .under_bg()
            .iter()
            .chain(layout.under_text())
            .chain(layout.above_text())
            .rev()
            .find(|d| hit(d.dst, point))?;
        let pixels = frame.pixels(draw.image_id)?;
        let mut top = draw.dst[1];
        if clicked
            && let Some(whole) = frame
                .placements()
                .iter()
                .rev()
                .find(|d| d.image_id == draw.image_id && hit(d.dst, point))
        {
            top = whole.dst[1];
        }
        Some((pixels, top))
    }

    pub fn hide(&mut self) {
        if self.reader.take().is_some() {
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    pub fn show(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        pane: &Pane,
        cell: (f32, f32),
        offset: egui::Vec2,
    ) {
        let reader = self.reader.get_or_insert_with(Overlay::default);
        let scale = ui.ctx().pixels_per_point();
        reader.offset = offset * vec2(cell.0, cell.1);
        if self.dirty.swap(false, Ordering::Relaxed) {
            pane.reader_images(cell, &mut reader.frame);
            reader.placements = reader.frame.placements();
            let mut previous = std::mem::take(&mut reader.textures);
            for draw in &reader.placements {
                let Some(key) = reader.frame.generation(draw.image_id) else {
                    continue;
                };
                reader.textures.entry(key).or_insert_with(|| {
                    previous.remove(&key).unwrap_or_else(|| {
                        let pic = reader.frame.pixels(draw.image_id).unwrap();
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [pic.width as usize, pic.height as usize],
                            &pic.rgba,
                        );
                        ui.ctx()
                            .load_texture("reader picture", image, Default::default())
                    })
                });
            }
        }
        let paint = ui.painter_at(rect);
        for draw in &reader.placements {
            if let Some(key) = reader.frame.generation(draw.image_id)
                && let Some(tex) = reader.textures.get(&key)
            {
                let [x, y, w, h] = draw.dst;
                let dst = Rect::from_min_size(
                    rect.min + (vec2(x, y) + reader.offset) / scale,
                    vec2(w, h) / scale,
                );
                paint.image(
                    tex.id(),
                    dst,
                    crop(draw.image_size, draw.src),
                    egui::Color32::WHITE,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_picture_hits_use_half_open_physical_rectangles() {
        let dst = [11., 19., 22., 38.];
        assert!(hit(dst, vec2(11., 19.)));
        assert!(!hit(dst, vec2(33., 19.)));
        assert!(!hit(dst, vec2(11., 57.)));
    }

    #[test]
    fn console_picture_hit_follows_reader_scroll() {
        let offset = vec2(-2., 3.);
        let dst = [3., 2., 4., 2.];
        assert!(hit(dst, vec2(1.5, 5.5) - offset));
        assert!(!hit(dst, vec2(5., 5.5) - offset));
    }

    #[test]
    fn links_cannot_launch_local_programs() {
        assert!(!web("file:///etc/passwd"));
        assert!(!web("javascript:alert(0)"));
        assert!(web("https://example.org/test"));
    }
    #[test]
    fn cropping_keeps_the_source_offset() {
        let uv = crop([400, 200], [100., 50., 200., 100.]);
        assert_eq!(uv.min, egui::pos2(0.25, 0.25));
        assert_eq!(uv.max, egui::pos2(0.75, 0.75));
    }
}
