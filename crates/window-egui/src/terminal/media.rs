use super::*;
use base64::Engine;
use tsumugi_term::Picture;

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

fn hit(pic: &Picture, at: egui::Vec2, offset: egui::Vec2) -> bool {
    let [x, y, w, h] = pic.dst;
    let at = at - offset;
    (x..x + w).contains(&at.x) && (y..y + h).contains(&at.y)
}

fn crop([width, height]: [u32; 2], [x, y, w, h]: [f32; 4]) -> Rect {
    let unit = vec2(width.max(1) as f32, height.max(1) as f32);
    Rect::from_min_size((vec2(x, y) / unit).to_pos2(), vec2(w, h) / unit)
}

type Decoded = (Vec<Picture>, HashMap<u64, egui::ColorImage>);
#[derive(Default)]
pub(super) struct Images {
    pub dirty: Arc<AtomicBool>,
    pending: Option<mpsc::Receiver<Decoded>>,
    pictures: Vec<Picture>,
    textures: HashMap<u64, egui::TextureHandle>,
}
fn decode(url: &str) -> Option<egui::ColorImage> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(url.strip_prefix("data:image/png;base64,")?)
        .ok()?;
    let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}
impl Images {
    pub(super) fn at(&self, point: egui::Vec2, offset: egui::Vec2) -> Option<&Picture> {
        self.pictures
            .iter()
            .rev()
            .find(|pic| self.textures.contains_key(&pic.shows) && hit(pic, point, offset))
    }

    pub fn show(
        &mut self,
        s: &Services,
        ui: &egui::Ui,
        rect: Rect,
        size: Size,
        p: &Arc<Pane>,
        offset: egui::Vec2,
    ) {
        if let Some(rx) = &self.pending
            && let Ok((pics, loaded)) = rx.try_recv()
        {
            self.pending = None;
            self.textures
                .retain(|key, _| pics.iter().any(|pic| pic.shows == *key));
            for (key, image) in loaded {
                self.textures.insert(
                    key,
                    ui.ctx()
                        .load_texture("terminal picture", image, Default::default()),
                );
            }
            self.pictures = pics;
        }
        if self.pending.is_none() && self.dirty.swap(false, Ordering::Relaxed) {
            if !p.has_images() {
                self.textures.clear();
                self.pictures.clear();
                return;
            }
            let known = self.textures.keys().copied().collect::<BTreeSet<_>>();
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let p = p.clone();
            let ctx = ui.ctx().clone();
            s.runtime.spawn_blocking(move || {
                let pics = p.pictures();
                let mut loaded = HashMap::new();
                for pic in &pics {
                    if !known.contains(&pic.shows)
                        && !loaded.contains_key(&pic.shows)
                        && let Some(img) = decode(&pic.url)
                    {
                        loaded.insert(pic.shows, img);
                    }
                }
                if tx.send((pics, loaded)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        let cell = vec2(size.cell_width as f32, size.cell_height as f32);
        let paint = ui.painter_at(rect);
        for pic in &self.pictures {
            if let Some(tex) = self.textures.get(&pic.shows) {
                let [x, y, w, h] = pic.dst;
                let dst =
                    Rect::from_min_size(rect.min + (vec2(x, y) + offset) * cell, vec2(w, h) * cell);
                paint.image(tex.id(), dst, crop(pic.size, pic.src), egui::Color32::WHITE);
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
        let pic = Picture {
            shows: 1,
            size: [10, 20],
            src: [0., 0., 10., 20.],
            dst: [3., 2., 4., 2.],
            url: "data:".into(),
        };
        let offset = vec2(-2., 3.);
        assert!(hit(&pic, vec2(1.5, 5.5), offset));
        assert!(!hit(&pic, vec2(5., 5.5), offset));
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
