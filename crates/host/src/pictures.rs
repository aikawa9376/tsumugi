//! The image files a session's conversation came across, each with a small
//! copy for the overview to list, and shown whole when asked.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use image::{DynamicImage, RgbaImage};
use tsumugi_agents::claude::links::ImageFile;
use tsumugi_term::picture::{THUMB_HEIGHT, THUMB_WIDTH, data_url, png, thumb};

/// The largest file shown as it is; a larger one is shown made smaller.
const WHOLE_FILE: u64 = 24 * 1024 * 1024;

/// The longest side of an image made smaller to be shown.
const SHOWN_SIDE: u32 = 4096;

/// The largest file read to make a small copy of.
const READ_FILE: u64 = 128 * 1024 * 1024;

/// When a file was last changed, and how long it is, which tell a small copy
/// made of it is still true.
pub type Stamp = (Option<SystemTime>, u64);

/// The stamp of the file at `path`; `None` when it is not a file.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((meta.modified().ok(), meta.len()))
}

/// The small copies of image files made so far, by path.
pub type Thumbs = HashMap<String, (Stamp, Option<Arc<str>>)>;

/// Bring `thumbs` up to date with `files`: a small copy is made of each
/// file new or changed, and a file gone is taken out of both.
pub fn refresh_thumbs(files: &mut Vec<ImageFile>, thumbs: &mut Thumbs) {
    files.retain(|f| {
        let Some(now) = stamp(Path::new(&f.path)) else {
            thumbs.remove(&f.path);
            return false;
        };
        if thumbs.get(&f.path).is_none_or(|(was, _)| *was != now) {
            thumbs.insert(f.path.clone(), (now, file_thumb(Path::new(&f.path))));
        }
        true
    });
    if thumbs.len() > files.len() * 2 + 64 {
        thumbs.retain(|p, _| files.iter().any(|f| f.path == *p));
    }
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// The image at `path`, decoded; an SVG is drawn with its longest side at
/// most `side` pixels.
fn decode(path: &Path, bytes: &[u8], side: u32) -> Option<DynamicImage> {
    if !is_svg(path) {
        return image::load_from_memory(bytes).ok();
    }
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = (side as f32 / size.width().max(size.height())).min(4.0);
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia's pixels are premultiplied; an image's are not.
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(DynamicImage::ImageRgba8(RgbaImage::from_raw(
        pixmap.width(),
        pixmap.height(),
        rgba,
    )?))
}

// Skip compressed payloads by length. A frame marker can also occur in
// comments, colour tables or the compressed pixels themselves.
fn animated(bytes: &[u8]) -> bool {
    match bytes {
        [b'G', b'I', b'F', ..] => gif_animation(bytes).unwrap_or(false),
        [b'R', b'I', b'F', b'F', ..] => webp_animation(bytes).unwrap_or(false),
        _ => false,
    }
}

fn gif_animation(mut bytes: &[u8]) -> Option<bool> {
    fn skip_palette(bytes: &[u8], flags: u8) -> Option<&[u8]> {
        let len = if flags & 0x80 == 0 {
            0
        } else {
            6 << (flags & 7)
        };
        bytes.get(len..)
    }

    let (header, rest) = bytes.split_first_chunk::<13>()?;
    bytes = skip_palette(rest, header[10])?;
    let mut seen = false;
    loop {
        let (&tag, rest) = bytes.split_first()?;
        bytes = match tag {
            0x21 => rest.get(1..)?,
            0x2c => {
                let (descriptor, rest) = rest.split_first_chunk::<9>()?;
                skip_palette(rest, descriptor[8])?.get(1..)?
            }
            _ => return Some(false),
        };
        loop {
            let (&len, rest) = bytes.split_first()?;
            bytes = rest.get(usize::from(len)..)?;
            if len == 0 {
                break;
            }
        }
        if tag == 0x2c {
            if seen {
                return Some(true);
            }
            seen = true;
        }
    }
}

fn webp_animation(bytes: &[u8]) -> Option<bool> {
    let (len, rest) = bytes.get(4..)?.split_first_chunk::<4>()?;
    let mut chunks = rest
        .get(..u32::from_le_bytes(*len) as usize)?
        .strip_prefix(b"WEBP")?;
    let mut seen = false;
    while !chunks.is_empty() {
        let (tag, rest) = chunks.split_first_chunk::<4>()?;
        let (len, rest) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        chunks = rest.get(len..)?.get(len % 2..)?;
        if tag == b"ANMF" && len >= 16 {
            if seen {
                return Some(true);
            }
            seen = true;
        }
    }
    Some(false)
}

// The phone crops previews to a square. Keep the play button in the
// centre so it also survives a crop of a wide picture.
fn play_thumb(image: &DynamicImage) -> Option<Arc<str>> {
    let mut small = if image.width() > THUMB_WIDTH || image.height() > THUMB_HEIGHT {
        image.thumbnail(THUMB_WIDTH, THUMB_HEIGHT).into_rgba8()
    } else {
        image.to_rgba8()
    };
    let (w, h) = small.dimensions();
    let r = 10;
    if w < 2 * r || h < 2 * r {
        let mut padded = RgbaImage::new(w.max(2 * r), h.max(2 * r));
        image::imageops::overlay(
            &mut padded,
            &small,
            i64::from(r.saturating_sub(w / 2)),
            i64::from(r.saturating_sub(h / 2)),
        );
        small = padded;
    }
    let (cx, cy) = (small.width() / 2, small.height() / 2);
    for y in 0..2 * r {
        for x in 0..2 * r {
            let dy = y.abs_diff(r);
            if x.abs_diff(r).pow(2) + dy.pow(2) < r * r {
                let pixel = if x >= 7 && x + dy * 3 / 2 <= 15 {
                    255
                } else {
                    32
                };
                small.put_pixel(
                    cx - r + x,
                    cy - r + y,
                    image::Rgba([pixel, pixel, pixel, 255]),
                );
            }
        }
    }
    thumb(&DynamicImage::ImageRgba8(small))
}

/// A small copy of the image file at `path`. One that cannot be decoded
/// here, as HEIC, is left to the window to show when it is small enough.
pub fn file_thumb(path: &Path) -> Option<Arc<str>> {
    let len = std::fs::metadata(path).ok()?.len();
    if len > READ_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    match decode(path, &bytes, THUMB_WIDTH) {
        Some(image) if bytes.len() as u64 <= WHOLE_FILE && animated(&bytes) => play_thumb(&image),
        Some(image) => thumb(&image),
        None if animated(&bytes) => None,
        None if len <= 1024 * 1024 => Some(data_url(mime(path), &bytes)),
        None => None,
    }
}

/// The image file at `path`, to show whole: as it is, or, when it is large,
/// made smaller.
pub fn file_shown(path: &Path) -> Option<Arc<str>> {
    let len = std::fs::metadata(path).ok()?.len();
    if len > READ_FILE {
        return None;
    }
    shown_bytes(path, &std::fs::read(path).ok()?)
}

/// The image `bytes` make, named `path` for its type, to show whole: as it
/// is, or, when it is large, made smaller.
pub fn shown_bytes(path: &Path, bytes: &[u8]) -> Option<Arc<str>> {
    if bytes.len() as u64 <= WHOLE_FILE {
        return Some(data_url(mime(path), bytes));
    }
    let image = decode(path, bytes, SHOWN_SIDE)?;
    let image = if image.width().max(image.height()) > SHOWN_SIDE {
        image.thumbnail(SHOWN_SIDE, SHOWN_SIDE)
    } else {
        image
    };
    Some(data_url("image/png", &png(&image)?))
}

/// The media type of the image file at `path`, by its extension.
fn mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use tsumugi_agents::claude::links::Touch;

    use super::*;

    fn small_size(url: &str) -> (u32, u32) {
        let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        let image = image::load_from_memory(&bytes).unwrap();
        (image.width(), image.height())
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tsumugi-pictures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(path: &Path, at_ms: Option<u64>) -> ImageFile {
        ImageFile {
            path: path.to_string_lossy().into_owned(),
            touch: Touch::Read,
            at_ms,
        }
    }

    #[test]
    fn an_image_file_gets_a_small_copy_and_one_gone_is_dropped() {
        let dir = scratch("files");
        let png = dir.join("a.png");
        DynamicImage::ImageRgba8(RgbaImage::new(300, 300))
            .save(&png)
            .unwrap();
        let svg = dir.join("b.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20"/></svg>"#,
        )
        .unwrap();
        let mut files = vec![
            file(&png, Some(2)),
            file(&dir.join("gone.png"), Some(3)),
            file(&svg, Some(1)),
        ];
        let mut thumbs = Thumbs::new();
        refresh_thumbs(&mut files, &mut thumbs);
        assert_eq!(files.len(), 2);
        let small = |p: &Path| small_size(thumbs[&*p.to_string_lossy()].1.as_deref().unwrap());
        assert_eq!(small(&png), (80, 80));
        assert_eq!(small(&svg), (40, 80));
        let keys: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            keys,
            [
                png.to_string_lossy().into_owned(),
                svg.to_string_lossy().into_owned()
            ]
        );
    }

    #[test]
    fn the_bytes_of_a_version_are_shown_with_the_type_its_name_gives() {
        let url = shown_bytes(Path::new("old/shot.PNG"), b"bytes").unwrap();
        assert!(url.starts_with("data:image/png;base64,"), "{url}");
        let url = shown_bytes(Path::new("logo.svg"), b"<svg/>").unwrap();
        assert!(url.starts_with("data:image/svg+xml;base64,"), "{url}");
    }

    #[test]
    fn a_file_not_decoded_here_is_shown_as_it_is_with_its_type() {
        let dir = scratch("raw");
        let heic = dir.join("p.HEIC");
        std::fs::write(&heic, b"not decoded here").unwrap();
        let url = file_thumb(&heic).unwrap();
        assert!(url.starts_with("data:image/heic;base64,"), "{url}");
        assert!(
            file_shown(&heic)
                .unwrap()
                .starts_with("data:image/heic;base64,")
        );
    }

    #[test]
    fn only_multi_frame_gifs_get_a_play_mark_and_open_with_all_frames() {
        let dir = scratch("animation");
        let path = dir.join("movie.gif");
        let mut gif = Vec::new();
        let still =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(60, 40, image::Rgba([255, 0, 0, 255])));
        let frame = || image::Frame::new(still.to_rgba8());
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            encoder.encode_frame(frame()).unwrap();
        }
        std::fs::write(&path, &gif).unwrap();
        assert_eq!(file_thumb(&path), thumb(&still));
        gif.clear();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            encoder.encode_frame(frame()).unwrap();
            encoder
                .encode_frame(image::Frame::new(RgbaImage::new(60, 40)))
                .unwrap();
        }
        std::fs::write(&path, &gif).unwrap();
        let preview = file_thumb(&path).unwrap();
        assert_eq!(small_size(&preview), (60, 40));
        assert_ne!(Some(preview), thumb(&still));
        assert_eq!(file_shown(&path).unwrap(), data_url("image/gif", &gif));
        let path = dir.join("still.png");
        still.save(&path).unwrap();
        assert_eq!(file_thumb(&path), thumb(&still));
    }

    #[test]
    fn a_small_animated_webp_keeps_its_picture_visible_around_the_mark() {
        let dir = scratch("webp");
        let path = dir.join("tiny.webp");
        let mut body =
            b"WEBPVP8X\x0a\0\0\0\x02\0\0\0\0\0\0\0\0\0ANIM\x06\0\0\0\0\0\0\0\0\0".to_vec();
        for colour in [[255, 0, 0], [0, 0, 255]] {
            let mut frame = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut frame)
                .encode(&colour, 1, 1, image::ExtendedColorType::Rgb8)
                .unwrap();
            let pixels = &frame[12..];
            body.extend_from_slice(b"ANMF");
            body.extend_from_slice(&(16 + pixels.len() as u32).to_le_bytes());
            body.extend_from_slice(&[0; 12]);
            body.extend_from_slice(&[100, 0, 0, 0]);
            body.extend_from_slice(pixels);
        }
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&(body.len() as u32).to_le_bytes());
        webp.extend_from_slice(&body);
        std::fs::write(&path, &webp).unwrap();
        let preview = file_thumb(&path).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(preview.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let small = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(small.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(
            small.get_pixel(small.width() / 2, small.height() / 2).0,
            [255; 4]
        );
        assert_eq!(file_shown(&path).unwrap(), data_url("image/webp", &webp));
    }

    #[test]
    fn frame_markers_inside_gif_comments_are_not_frames() {
        let mut gif = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
        let frame = b",\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0";
        gif.extend_from_slice(frame);
        gif.extend_from_slice(&[0x21, 0xfe, frame.len() as u8]);
        gif.extend_from_slice(frame);
        gif.extend_from_slice(b"\0;");
        assert!(!animated(&gif));
        gif.pop();
        gif.extend_from_slice(frame);
        gif.push(b';');
        assert!(animated(&gif));
    }

    #[test]
    fn webp_counts_frame_chunks_and_skips_padding_and_embedded_tags() {
        let mut body = b"WEBPJUNK\x05\0\0\0ANMF!\0".to_vec();
        for frames in 1..=2 {
            body.extend_from_slice(b"ANMF\x10\0\0\0");
            body.extend_from_slice(&[0; 16]);
            let mut webp = b"RIFF".to_vec();
            webp.extend_from_slice(&(body.len() as u32).to_le_bytes());
            webp.extend_from_slice(&body);
            assert_eq!(animated(&webp), frames == 2);
            assert!(!animated(&webp[..webp.len() - 1]));
        }
    }
}
