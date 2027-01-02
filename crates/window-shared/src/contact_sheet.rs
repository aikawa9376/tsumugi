//! A recording of the screen as one picture: the frames that show its changes,
//! each under a caption with the time it was taken. The phone draws the same
//! sheet of a video (`ContactSheet.kt`): a number changed here changes there too.

use image::{Rgba, RgbaImage, imageops};
use resvg::{tiny_skia, usvg};
use tsumugi_protocol::MAX_KEPT_FILE_BYTES;

const OUTER_PAD: u32 = 16;
const GUTTER: u32 = 12;
const HEADER_HEIGHT: u32 = 32;
const CAPTION_HEIGHT: u32 = 28;
const MAX_EDGE: u32 = 2048;
const MOST_COLUMNS: u32 = 5;
const MOST_EMPTY_PLACES: u32 = 2;
const NARROW_SHEET: u32 = 480;
const NARROW_TILE: u32 = 170;
/// Frames that differ by less than this look the same.
const SAME_FRAME: f64 = 3.0;
/// The longer side of the copies frames are compared at.
const THUMBNAIL_EDGE: u32 = 32;
/// The most bytes of frames a recording holds.
const MOST_HELD_BYTES: usize = 256 * 1024 * 1024;

/// Where the frames sit on their sheet; every tile is a caption above its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    count: u32,
    columns: u32,
    rows: u32,
    tile_width: u32,
    tile_height: u32,
}

impl Layout {
    fn width(self) -> u32 {
        2 * OUTER_PAD + self.columns * self.tile_width + (self.columns - 1) * GUTTER
    }

    fn height(self) -> u32 {
        2 * OUTER_PAD
            + HEADER_HEIGHT
            + self.rows * (CAPTION_HEIGHT + self.tile_height)
            + (self.rows - 1) * GUTTER
    }

    fn tile_left(self, index: u32) -> u32 {
        OUTER_PAD + index % self.columns * (self.tile_width + GUTTER)
    }

    fn tile_top(self, index: u32) -> u32 {
        OUTER_PAD
            + HEADER_HEIGHT
            + index / self.columns * (CAPTION_HEIGHT + self.tile_height + GUTTER)
    }
}

/// The grid that shows `count` frames of one size largest on a sheet no longer
/// than `max_edge`, never a frame larger than its source.
fn layout(count: u32, frame_width: u32, frame_height: u32, max_edge: u32) -> Layout {
    let (frame_width, frame_height) = (frame_width.max(1), frame_height.max(1));
    let aspect_off = |l: &Layout| (f64::from(l.width()) / f64::from(l.height())).ln().abs();
    (1..=count.clamp(1, MOST_COLUMNS))
        .filter_map(|columns| {
            let rows = count.div_ceil(columns);
            if columns * rows - count > MOST_EMPTY_PLACES {
                return None;
            }
            let width_room =
                max_edge.saturating_sub(2 * OUTER_PAD + GUTTER * (columns - 1)) / columns;
            let height_room = max_edge.saturating_sub(
                2 * OUTER_PAD + HEADER_HEIGHT + GUTTER * (rows - 1) + CAPTION_HEIGHT * rows,
            ) / rows;
            let width_for_height =
                u64::from(height_room) * u64::from(frame_width) / u64::from(frame_height);
            let width = u64::from(frame_width)
                .min(u64::from(width_room))
                .min(width_for_height)
                .max(1) as u32;
            let height =
                (u64::from(width) * u64::from(frame_height) / u64::from(frame_width)).max(1) as u32;
            Some(Layout {
                count,
                columns,
                rows,
                tile_width: width,
                tile_height: height,
            })
        })
        .min_by(|a, b| {
            b.tile_width
                .cmp(&a.tile_width)
                .then((a.columns * a.rows - a.count).cmp(&(b.columns * b.rows - b.count)))
                .then(aspect_off(a).total_cmp(&aspect_off(b)))
        })
        // One column always leaves no place empty.
        .unwrap_or(Layout {
            count,
            columns: 1,
            rows: count.max(1),
            tile_width: 1,
            tile_height: 1,
        })
}

/// `MM:SS.d` from the start of a recording.
fn stamp(milliseconds: u64) -> String {
    let tenths = milliseconds / 100;
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        tenths % 600 / 10,
        tenths % 10
    )
}

fn most_frames(duration_ms: u64) -> usize {
    match duration_ms {
        0..2_000 => 4,
        2_000..5_000 => 6,
        _ => 9,
    }
}

/// A copy small enough to compare frames by.
fn thumbnail(image: &RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let longer = width.max(height).max(THUMBNAIL_EDGE);
    let edge = |side: u32| (side * THUMBNAIL_EDGE / longer).max(1);
    imageops::thumbnail(image, edge(width), edge(height))
}

/// The mean difference of the colour channels of two thumbnails, 0 to 255,
/// over the sixteenth of their pixels that changed most: over all of them a
/// menu or a panel that changes on a dark screen is lost.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    if a.dimensions() != b.dimensions() || a.is_empty() {
        return 255.0;
    }
    let mut changes: Vec<u32> = a
        .pixels()
        .zip(b.pixels())
        .map(|(a, b)| (0..3).map(|c| u32::from(a.0[c].abs_diff(b.0[c]))).sum())
        .collect();
    changes.sort_unstable_by(|a, b| b.cmp(a));
    changes.truncate((changes.len() / 16).max(1));
    f64::from(changes.iter().sum::<u32>()) / (changes.len() * 3) as f64
}

/// Which of the thumbnails, in time order, go on the sheet: each that looks
/// unlike the one kept before it, and of more than `most` the first, the last
/// and the largest change in each equal run between them.
fn choose(thumbnails: &[&RgbaImage], most: usize) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::new();
    let mut changes: Vec<f64> = Vec::new();
    for (index, thumbnail) in thumbnails.iter().enumerate() {
        let change = kept
            .last()
            .map_or(0.0, |&last| difference(thumbnails[last], thumbnail));
        if kept.is_empty() || change >= SAME_FRAME {
            kept.push(index);
            changes.push(change);
        }
    }
    if kept.len() <= most {
        return kept;
    }
    let inner = kept.len() - 2;
    let runs = most.saturating_sub(2);
    let mut chosen = vec![kept[0]];
    for run in 0..runs {
        let places = 1 + inner * run / runs..1 + inner * (run + 1) / runs;
        // The first of equal changes, as the phone takes it.
        let mut best = places.start;
        for place in places {
            if changes[place] > changes[best] {
                best = place;
            }
        }
        chosen.push(kept[best]);
    }
    chosen.extend(kept.last());
    chosen
}

/// [`choose`], with the last frame on the sheet whether or not it changed:
/// where a recording ended is part of what it shows.
fn choose_ending_on_last(thumbnails: &[&RgbaImage], most: usize) -> Vec<usize> {
    let chosen = choose(thumbnails, most);
    let Some(last) = thumbnails.len().checked_sub(1) else {
        return chosen;
    };
    if chosen.last() == Some(&last) {
        return chosen;
    }
    let mut chosen = choose(thumbnails, most - 1);
    if chosen.last() != Some(&last) {
        chosen.push(last);
    }
    chosen
}

/// A frame of a recording, and when its capture began.
pub struct Frame {
    milliseconds: u64,
    image: RgbaImage,
    thumbnail: RgbaImage,
    /// From the frame kept before it.
    change: f64,
}

impl Frame {
    fn bytes(&self) -> usize {
        self.image.as_raw().len()
    }
}

/// The frames of a recording under way that are worth holding, scaled to
/// what a sheet can show.
pub struct Frames {
    kept: Vec<Frame>,
    /// The latest frame, where it looks like the last kept.
    tail: Option<Frame>,
    most_bytes: usize,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            tail: None,
            most_bytes: MOST_HELD_BYTES,
        }
    }
}

impl Frames {
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub fn push(&mut self, milliseconds: u64, image: RgbaImage) {
        let (width, height) = image.dimensions();
        let longer = width.max(height);
        let image = if longer > MAX_EDGE {
            let edge = |side: u32| {
                (u64::from(side) * u64::from(MAX_EDGE) / u64::from(longer)).max(1) as u32
            };
            imageops::resize(
                &image,
                edge(width),
                edge(height),
                imageops::FilterType::Triangle,
            )
        } else {
            image
        };
        let thumbnail = thumbnail(&image);
        let change = self
            .kept
            .last()
            .map(|last| difference(&last.thumbnail, &thumbnail));
        let frame = Frame {
            milliseconds,
            image,
            thumbnail,
            change: change.unwrap_or(0.0),
        };
        if change.is_none_or(|change| change >= SAME_FRAME) {
            self.kept.push(frame);
            self.tail = None;
        } else {
            self.tail = Some(frame);
        }
        self.trim();
    }

    /// Let go of the smallest changes between the first and the last kept
    /// until what is held fits.
    fn trim(&mut self) {
        while self.held() > self.most_bytes && self.kept.len() > 2 {
            let smallest = (1..self.kept.len() - 1)
                .min_by(|&a, &b| self.kept[a].change.total_cmp(&self.kept[b].change))
                .unwrap_or(1);
            self.kept.remove(smallest);
            self.kept[smallest].change = difference(
                &self.kept[smallest - 1].thumbnail,
                &self.kept[smallest].thumbnail,
            );
        }
    }

    fn held(&self) -> usize {
        self.kept.iter().chain(&self.tail).map(Frame::bytes).sum()
    }

    fn into_all(mut self) -> Vec<Frame> {
        self.kept.extend(self.tail.take());
        self.kept
    }
}

/// A finished sheet.
pub struct Sheet {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// One way to write a sheet: PNG without a quality, otherwise JPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Encoding {
    max_edge: u32,
    quality: Option<u8>,
}

/// The first encoding, sharpest first, whose bytes are at most `most`.
fn first_fitting(
    most: usize,
    mut encode: impl FnMut(Encoding) -> Result<Vec<u8>, String>,
) -> Result<Option<(Encoding, Vec<u8>)>, String> {
    for max_edge in [MAX_EDGE, 1600, 1280] {
        for quality in [None, Some(86), Some(80), Some(74)] {
            let step = Encoding { max_edge, quality };
            let bytes = encode(step)?;
            if bytes.len() <= most {
                return Ok(Some((step, bytes)));
            }
        }
    }
    Ok(None)
}

/// The sheet of a recording that took `duration_ms` of a part of the screen of
/// `source`, its width and height in pixels.
pub fn compose(frames: Frames, duration_ms: u64, source: [u32; 2]) -> Result<Sheet, String> {
    let frames = frames.into_all();
    let thumbnails: Vec<&RgbaImage> = frames.iter().map(|f| &f.thumbnail).collect();
    let chosen: Vec<&Frame> = choose_ending_on_last(&thumbnails, most_frames(duration_ms))
        .into_iter()
        .map(|i| &frames[i])
        .collect();
    if chosen.is_empty() {
        return Err("Nothing was recorded".into());
    }
    let fonts = crate::annotation::fonts();
    let mut drawn: Option<(u32, RgbaImage)> = None;
    let found = first_fitting(MAX_KEPT_FILE_BYTES as usize, |step| {
        if drawn
            .as_ref()
            .is_none_or(|(edge, _)| *edge != step.max_edge)
        {
            let layout = layout(chosen.len() as u32, source[0], source[1], step.max_edge);
            let sheet = draw(&chosen, layout, duration_ms, source, fonts.clone())?;
            drawn = Some((step.max_edge, sheet));
        }
        let (_, sheet) = drawn.as_ref().ok_or("The sheet was not drawn")?;
        encode(sheet, step.quality)
    })?;
    let (step, data) = found.ok_or("Could not fit the clip under the attachment size limit")?;
    Ok(Sheet {
        mime: if step.quality.is_none() {
            "image/png"
        } else {
            "image/jpeg"
        },
        data,
    })
}

fn encode(sheet: &RgbaImage, quality: Option<u8>) -> Result<Vec<u8>, String> {
    let Some(quality) = quality else {
        return crate::annotation::png(sheet).map_err(|e| e.to_string());
    };
    let rgb = image::DynamicImage::ImageRgba8(sheet.clone()).into_rgb8();
    let mut bytes = Vec::new();
    rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
        &mut bytes, quality,
    ))
    .map_err(|e| e.to_string())?;
    Ok(bytes)
}

const SHEET: Rgba<u8> = Rgba([0x11, 0x13, 0x18, 255]);
const CAPTION: Rgba<u8> = Rgba([0x1B, 0x1F, 0x27, 255]);
const LINE: Rgba<u8> = Rgba([0x3A, 0x40, 0x4D, 255]);
const SUMMARY: &str = "#A0A6B2";
const NUMBER: &str = "#9AA0AA";
const STAMP: &str = "#F2F4F8";
const FAMILY: &str = "JetBrainsMono Nerd Font Mono";

fn caption_size(tile_width: u32) -> u32 {
    match tile_width {
        w if w < NARROW_TILE => 14,
        w if w >= 800 => 16,
        _ => 15,
    }
}

/// A caption's number, dropped from a narrow tile, and its time.
fn caption(index: usize, milliseconds: u64, tile_width: u32) -> (Option<String>, String) {
    (
        (tile_width >= NARROW_TILE).then(|| format!("#{}", index + 1)),
        stamp(milliseconds),
    )
}

/// The two ends of the bar over the frames; the right one is dropped from a
/// narrow sheet.
fn summary(
    count: usize,
    duration_ms: u64,
    source: [u32; 2],
    sheet_width: u32,
) -> (String, Option<String>) {
    (
        format!("{count} frames · {}", stamp(duration_ms)),
        (sheet_width >= NARROW_SHEET)
            .then(|| format!("{}×{} · left → right", source[0], source[1])),
    )
}

fn fill(sheet: &mut RgbaImage, left: u32, top: u32, width: u32, height: u32, color: Rgba<u8>) {
    for y in top..(top + height).min(sheet.height()) {
        for x in left..(left + width).min(sheet.width()) {
            sheet.put_pixel(x, y, color);
        }
    }
}

fn draw(
    frames: &[&Frame],
    layout: Layout,
    duration_ms: u64,
    source: [u32; 2],
    fontdb: std::sync::Arc<usvg::fontdb::Database>,
) -> Result<RgbaImage, String> {
    let (width, height) = (layout.width(), layout.height());
    let mut sheet = RgbaImage::from_pixel(width, height, SHEET);

    let (count, size) = summary(frames.len(), duration_ms, source, width);
    let middle = OUTER_PAD + HEADER_HEIGHT / 2;
    let mut text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="{FAMILY}"><g font-size="14" fill="{SUMMARY}" dominant-baseline="central"><text x="{OUTER_PAD}" y="{middle}">{count}</text>"#
    );
    if let Some(size) = size {
        // The face advances 0.6 of its size for every character.
        let wide = |s: &str| s.chars().count() as f64 * 14.0 * 0.6;
        let end = width - OUTER_PAD;
        if f64::from(end) - wide(&size) >= f64::from(OUTER_PAD + GUTTER) + wide(&count) {
            text += &format!(r#"<text x="{end}" y="{middle}" text-anchor="end">{size}</text>"#);
        }
    }
    text += "</g>";

    let letters = caption_size(layout.tile_width);
    for (index, frame) in frames.iter().enumerate() {
        let x = layout.tile_left(index as u32);
        let y = layout.tile_top(index as u32);
        let (w, h) = (layout.tile_width, layout.tile_height);
        let top = y + CAPTION_HEIGHT;
        fill(&mut sheet, x, y, w, CAPTION_HEIGHT, CAPTION);
        fill(&mut sheet, x, top - 1, w, 1, LINE);
        let scaled = imageops::resize(&frame.image, w, h, imageops::FilterType::Triangle);
        imageops::overlay(&mut sheet, &scaled, i64::from(x), i64::from(top));
        // Just outside the tile, so that no pixel of the frame is covered.
        let tall = CAPTION_HEIGHT + h;
        fill(&mut sheet, x - 1, y - 1, w + 2, 1, LINE);
        fill(&mut sheet, x - 1, y + tall, w + 2, 1, LINE);
        fill(&mut sheet, x - 1, y, 1, tall, LINE);
        fill(&mut sheet, x + w, y, 1, tall, LINE);

        let (ordinal, time) = caption(index, frame.milliseconds, w);
        let line = y + CAPTION_HEIGHT / 2;
        let at = x + 8;
        let ordinal = ordinal.map_or_else(String::new, |n| {
            format!(r#"<tspan fill="{NUMBER}">{n}</tspan>"#)
        });
        let dx = if ordinal.is_empty() { 0 } else { 8 };
        text += &format!(
            r#"<clipPath id="c{index}"><rect x="{x}" y="{y}" width="{w}" height="{CAPTION_HEIGHT}"/></clipPath><g clip-path="url(#c{index})"><text x="{at}" y="{line}" font-size="{letters}" font-weight="bold" dominant-baseline="central">{ordinal}<tspan dx="{dx}" fill="{STAMP}">{time}</tspan></text></g>"#
        );
    }
    text += "</svg>";

    let options = usvg::Options {
        fontdb,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&text, &options).map_err(|e| e.to_string())?;
    let mut layer =
        tiny_skia::Pixmap::new(width, height).ok_or("Cannot allocate the sheet's text")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut layer.as_mut());
    for (base, mark) in sheet.pixels_mut().zip(layer.pixels()) {
        if mark.alpha() != 0 {
            use image::Pixel as _;
            let p = mark.demultiply();
            base.blend(&Rgba([p.red(), p.green(), p.blue(), p.alpha()]));
        }
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests;
